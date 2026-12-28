//! A history that nobody made, for the page's pictures and tests: a level by
//! the sea, a rifle, a wall, a menu, a sound and a script, all invented and
//! drawn here. Nothing in it is from a game.

use std::sync::Arc;

use resvg::{tiny_skia, usvg};

use crate::app::map_pack::Picture;
use crate::app::changes_rows::RowKey;
use crate::app::past::{Art, Book, Choice, Clash, Detail, Drawing, Entry, Hold, Kind, Moved, Past, Sides, Stands, TextRow, Thing, Value, Wave, Who};

const LAND: &str = include_str!("samples/land.svg");
const RIFLE: &str = include_str!("samples/rifle.svg");
const MENU: &str = include_str!("samples/menu.svg");

/// Half past four in the afternoon at Greenwich, 27 December 2026.
pub(crate) const NOW: u64 = 1_798_389_000_000;
const MINUTE: u64 = 60_000;
const DAY: u64 = 24 * 60 * MINUTE;

const COAST: &str = "Coast";
const WEAPONS: &str = "Harder weapons";

/// A drawing with only the named groups of those that are not always there.
fn draw(svg: &str, only: &[&str]) -> Art {
    let mut text = svg.to_owned();
    for name in only {
        text = text.replace(&format!("<g only=\"{name}\""), "<g");
    }
    let text = text.replace("<g only=", "<g display=\"none\" class=");
    let tree = usvg::Tree::from_str(&text, &usvg::Options::default()).expect("a drawing");
    let size = tree.size().to_int_size();
    let mut pixels = tiny_skia::Pixmap::new(size.width(), size.height()).expect("room for it");
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut pixels.as_mut());
    // Every one covers its whole picture, so its colours are as they are.
    Arc::new(Picture { width: size.width(), height: size.height(), rgba: pixels.take() })
}

/// A wall, 64 pixels a side: red, or grey with moss in its joints.
fn wall(mossy: bool) -> Art {
    const SIDE: usize = 64;
    let mut rgba = Vec::with_capacity(SIDE * SIDE * 4);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let row = y / 8;
            let along = x + if row % 2 == 0 { 0 } else { 8 };
            let brick = (row * 31 + along % SIDE / 16 * 17) % 7;
            let grain = (x * 7 + y * 13 + x * y) % 9;
            let joint = y % 8 == 7 || along % 16 == 15;
            let light = 1.0 + brick as f32 * 0.05 + grain as f32 * 0.012 - if y % 8 == 6 { 0.12 } else { 0.0 };
            let ink = match (mossy, joint) {
                (false, false) => [118.0, 62.0, 48.0],
                (false, true) => [70.0, 62.0, 56.0],
                (true, true) if grain > 2 => [58.0, 92.0, 44.0],
                (true, true) => [54.0, 56.0, 52.0],
                (true, false) if y % 8 == 0 && grain > 4 => [72.0, 104.0, 56.0],
                (true, false) => [104.0, 106.0, 102.0],
            };
            rgba.extend(ink.map(|v: f32| (v * light).clamp(0.0, 255.0) as u8));
            rgba.push(255);
        }
    }
    Arc::new(Picture { width: SIDE as u32, height: SIDE as u32, rgba })
}

/// A shot: a crack, then a tail that dies away as fast as `dies` says.
fn shot(seconds: f32, dies: f32) -> Wave {
    let peaks = (0..600)
        .map(|n| n as f32 / 600.0 * seconds)
        .map(|at| {
            let rough = 0.55 + 0.45 * ((at * 947.0).sin() * (at * 311.0).cos()).abs();
            let loud = if at < 0.012 { at / 0.012 } else { (-(at - 0.012) * dies).exp() } * rough;
            [-loud * 0.9, loud]
        })
        .collect();
    Wave { peaks, seconds }
}

fn value(name: &str, was: &str, is: &str, share: Option<[f32; 2]>) -> Value {
    Value { id: name.to_lowercase(), name: name.into(), was: was.into(), is: is.into(), share, ..Value::default() }
}

fn pictures(before: Option<Art>, after: Option<Art>) -> Sides {
    Sides::Pictures { before, after, pixels: false, moved: Vec::new() }
}

fn thing(name: &str, note: &str, kind: Kind, sides: Sides, values: Vec<Value>) -> Thing {
    Thing { id: name.to_lowercase(), name: name.into(), note: note.into(), kind, sides, values, ..Thing::default() }
}

fn one(name: &str, kind: Kind, sides: Sides, values: Vec<Value>) -> Detail {
    Detail { things: vec![thing(name, "", kind, sides, values)], ..Detail::default() }
}

const DAYLIGHT: [&str; 4] = ["day", "hill-low", "ruin", "crates-was"];

fn hill() -> Detail {
    let sides = pictures(Some(draw(LAND, &DAYLIGHT)), Some(draw(LAND, &["day", "hill-high", "ruin", "crates-was"])));
    one("The ground by the ruin", Kind::Level, sides, vec![
        value("Highest point", "2.1 units", "9.4 units", Some([0.17, 0.78])),
        value("Steepest slope", "8 degrees", "31 degrees", Some([0.09, 0.34])),
        value("Ground changed", "", "412 square units", None),
        value("Grass", "All over", "Below 7 units", None),
    ])
}

/// How the two crates stood and stand, over the drawing.
fn crates() -> Vec<Moved> {
    let part = |[a, b]: [f32; 2], [c, d]: [f32; 2]| [a / 960.0, b / 540.0, c / 960.0, d / 540.0];
    vec![
        Moved { name: "Crate".into(), was: part([418.0, 406.0], [458.0, 452.0]), is: part([308.0, 383.0], [352.0, 432.0]) },
        Moved { name: "Small crate".into(), was: part([464.0, 420.0], [496.0, 452.0]), is: part([358.0, 397.0], [392.0, 432.0]) },
    ]
}

fn outpost() -> Detail {
    let before = draw(LAND, &DAYLIGHT);
    let after = draw(LAND, &["day", "hill-low", "ruin", "base", "crates-is"]);
    let whole = Sides::Pictures { before: Some(before.clone()), after: Some(after.clone()), pixels: false, moved: crates() };
    let place = |x: &str, y: &str| vec![value("Place", "", x, None), value("Faces", "", y, None), value("Team", "", "Defenders", None)];
    Detail {
        asked: "a small outpost on the left, with the crates by its door".into(),
        things: vec![
            thing("The whole view", "2 moved, 3 new", Kind::Level, whole, Vec::new()),
            thing("Outpost", "New", Kind::Object, pictures(None, Some(after.clone())), place("-41.2, 18.0, 2.1", "South east")),
            thing("Flagpole", "New", Kind::Object, pictures(None, Some(after.clone())), place("-44.0, 18.6, 5.8", "South east")),
            thing("Crate", "Moved", Kind::Object, pictures(Some(before.clone()), Some(after.clone())), vec![
                value("Place", "-2.6, 9.1, 2.0", "-14.8, 11.0, 2.1", None),
                value("Turned", "0 degrees", "12 degrees", Some([0.0, 0.03])),
            ]),
            Thing { left_out: true, ..thing("Lamp over the door", "New", Kind::Object, pictures(None, Some(after)), place("-39.9, 17.1, 4.4", "South")) },
        ],
        ..Detail::default()
    }
}

fn night() -> Detail {
    let was = draw(LAND, &["night", "moon-high", "hill-low", "ruin-night"]);
    let is = draw(LAND, &["night", "moon-low", "hill-low", "ruin-night"]);
    one("Coast at night", Kind::Sky, pictures(Some(was), Some(is)), vec![
        value("Moon, above the sea", "52 degrees", "14 degrees", Some([0.58, 0.16])),
        value("Moon, size", "1.0", "2.7", Some([0.2, 0.54])),
        value("Moonlight", "0.35", "0.60", Some([0.35, 0.6])),
        value("Mist", "None", "Thin, by the water", None),
    ])
}

fn rifle_pictures() -> [Art; 2] {
    [draw(RIFLE, &["barrel-was", "scope-was"]), draw(RIFLE, &["barrel-is", "scope-is"])]
}

fn rifle() -> Detail {
    let [was, is] = rifle_pictures();
    one("Rifle", Kind::Model, pictures(Some(was), Some(is)), vec![
        value("Barrel", "0.42 units", "0.68 units", Some([0.42, 0.68])),
        value("Scope", "Short", "Long", None),
        value("Triangles", "2,140", "2,612", Some([0.43, 0.52])),
    ])
}

fn harder() -> Detail {
    let [_, is] = rifle_pictures();
    one("Rifle", Kind::Values, pictures(Some(is.clone()), Some(is)), vec![
        value("Damage, least", "14", "18", Some([0.28, 0.36])),
        value("Damage, most", "18", "24", Some([0.36, 0.48])),
        value("Shots in a burst", "3", "4", Some([0.3, 0.4])),
        value("Burst every", "0.55 seconds", "0.48 seconds", Some([0.55, 0.48])),
        value("Shots in a magazine", "36", "40", Some([0.36, 0.4])),
        value("Reload", "2.1 seconds", "1.8 seconds", Some([0.42, 0.36])),
        value("Zoom", "2 times", "4 times", Some([0.2, 0.4])),
        value("Kick", "0.8", "1.1", Some([0.4, 0.55])),
        value("Name on screen", "Rifle", "Long rifle", None),
        value("Hit effect", "Sparks, small", "Sparks, large", None),
    ])
}

fn bricks() -> Detail {
    let sides = Sides::Pictures { before: Some(wall(false)), after: Some(wall(true)), pixels: true, moved: Vec::new() };
    one("Wall by the gate", Kind::Texture, sides, vec![value("Size", "64 by 64", "64 by 64", None), value("Levels it is in", "3", "3", None)])
}

fn menu() -> Detail {
    one("Main menu", Kind::Menu, pictures(Some(draw(MENU, &["menu-was"])), Some(draw(MENU, &["menu-is"]))), vec![
        value("Rows", "4", "5", Some([0.4, 0.5])),
        value("Row 3", "Multiplayer", "Firefight", None),
    ])
}

fn sound() -> Detail {
    one("Rifle, one shot", Kind::Sound, Sides::Waves { before: Some(shot(0.62, 9.0)), after: Some(shot(0.94, 4.6)) }, vec![
        value("Length", "0.62 seconds", "0.94 seconds", Some([0.31, 0.47])),
        value("Loudness", "-6 dB", "-4 dB", Some([0.7, 0.8])),
    ])
}

fn script() -> Detail {
    const TEXT: &str = "= rules \"King of the hill\" 1\n= type king\n= uses king\n= \n= settings {\n=     time_limit = 10\n-     score_limit = 100\n+     score_limit = 150\n=     teams = yes\n=     shields = normal\n=     radar = on\n=     respawn = 5\n=     suicide = 5\n=     vehicles = no\n=     weapons = map\n= }\n= \n= on hill.moved {\n=     say \"The hill has moved\"\n+     play \"hill_moved\"\n+     mark hill for 5 seconds\n= }\n= \n= on player.died {\n-     score killer 1\n+     when victim in hill { score killer 2 }\n= }\n";
    let (mut was, mut is) = (0, 0);
    let mut rows: Vec<TextRow> = Vec::new();
    for line in TEXT.lines() {
        let (mark, words) = line.split_at(2);
        let words = words.to_owned();
        if mark != "+ " {
            was += 1;
        }
        if mark != "- " {
            is += 1;
        }
        match mark {
            "- " => rows.push(TextRow { was: Some((was, words)), is: None }),
            "+ " => match rows.last_mut().filter(|r| r.is.is_none()) {
                Some(row) => row.is = Some((is, words)),
                None => rows.push(TextRow { was: None, is: Some((is, words)) }),
            },
            _ => rows.push(TextRow { was: Some((was, words.clone())), is: Some((is, words)) }),
        }
    }
    one("King of the hill", Kind::Script, Sides::Text(rows), Vec::new())
}

fn entry(key: &str, ago: u64, words: &str, kind: Kind, edits: usize, package: &str) -> Entry {
    Entry { key: key.into(), words: words.into(), at: NOW - ago * MINUTE, kind, edits, package: package.into(), ..Entry::default() }
}

fn point(key: &str, ago: u64, words: &str, by_itself: bool) -> Entry {
    Entry { stands: Stands::Point { by_itself }, ..entry(key, ago, words, Kind::Package, 0, "") }
}

/// Today: a morning and an afternoon.
fn today() -> Vec<Entry> {
    vec![
        entry("harder", 24, "Rifle hits harder", Kind::Values, 10, WEAPONS),
        entry("rifle", 41, "Rifle has a longer barrel and scope", Kind::Model, 3, WEAPONS),
        entry("sound", 58, "Rifle sounds heavier", Kind::Sound, 1, WEAPONS),
        point("before-hill", 66, "Before the hill", false),
        entry("hill", 72, "Hill by the ruin raised", Kind::Level, 14, COAST),
        entry("night", 83, "Night sky, moon low", Kind::Sky, 6, COAST),
        Entry { stands: Stands::Undone, about: "Undone at 14:49".into(), ..entry("fog", 98, "Thick fog over the water", Kind::Sky, 3, COAST) },
        entry("bricks", 251, "Moss on the wall by the gate", Kind::Texture, 1, COAST),
        entry("menu", 268, "Firefight on the main menu", Kind::Menu, 2, "Menus"),
        Entry { who: Who::Assistant, ..entry("script", 290, "A kill on the hill scores two", Kind::Script, 4, "Game types") },
    ]
}

fn waits() -> Vec<Entry> {
    vec![
        Entry { stands: Stands::Waiting, who: Who::Assistant, ..entry("outpost", 3, "An outpost on the left, crates by its door", Kind::Object, 5, COAST) },
        Entry { stands: Stands::Waiting, who: Who::Agent, by: "weapon-tuning".into(), ..entry("kick", 12, "Rifle kicks less when crouched", Kind::Values, 2, WEAPONS) },
    ]
}

fn unsaved() -> Vec<Entry> {
    vec![
        Entry { stands: Stands::Unsaved, ..entry("moon", 1, "Moon a little larger", Kind::Sky, 2, COAST) },
        Entry { stands: Stands::Unsaved, ..entry("gate", 2, "Gate turned to the road", Kind::Object, 1, COAST) },
    ]
}

/// The history with these entries, as the page has it once it is read.
fn past(entries: Vec<Entry>, details: &[(&str, Detail)], picked: &str) -> Past {
    let mut past = Past::invented(NOW);
    let [day, night, high] = [draw(LAND, &DAYLIGHT), draw(LAND, &["night", "moon-low", "hill-low", "ruin-night"]), draw(LAND, &["day", "hill-high", "ruin"])];
    let base = draw(LAND, &["day", "hill-low", "ruin", "base", "crates-is"]);
    let [_, rifle] = rifle_pictures();
    let (wall, menu) = (wall(true), draw(MENU, &["menu-is"]));
    for entry in &entries {
        let art = match (entry.kind, entry.key.as_str()) {
            (_, "outpost") => &base,
            (_, "hill") => &high,
            (Kind::Sky, _) => &night,
            (Kind::Level | Kind::Object, _) => &day,
            (Kind::Model | Kind::Values, _) => &rifle,
            (Kind::Texture, _) => &wall,
            (Kind::Menu, _) => &menu,
            // A sound, a script and words have their icon.
            _ => continue,
        };
        past.small.insert(entry.key.clone(), art.clone());
    }
    past.book = Some(Arc::new(Book::new(entries.into_iter().map(Arc::new).collect())));
    past.details = details.iter().map(|(key, detail)| ((*key).to_owned(), Arc::new(detail.clone()))).collect();
    past.pick(Some(picked.to_owned()));
    past
}

/// The item of [`holds`] that is a file.
pub(crate) const RULES: &str = "rules/slayer_pro.rules";

/// What a package changes of the game: eight things by its patches `p-0001`
/// to `p-0008`, and a script of its own.
pub(crate) fn holds() -> Vec<Hold> {
    let crate_moved = Detail { things: vec![outpost().things.swap_remove(3)], ..Detail::default() };
    let all = [hill(), night(), crate_moved, rifle(), harder(), bricks(), menu(), sound()];
    let mut out: Vec<Hold> = Vec::new();
    for (n, mut detail) in all.into_iter().enumerate() {
        let key = format!("p-{:04}", n + 1);
        let mut thing = detail.things.swap_remove(0);
        for (line, value) in thing.values.iter_mut().enumerate() {
            value.id = format!("{key}/{line}");
        }
        thing.id = format!("invented {n}");
        thing.note = crate::app::frame::plural(thing.values.len(), "value", "values");
        out.push(Hold { thing, keys: vec![RowKey::Patch(key)], item: None });
    }
    let key = RowKey::Item(RULES.into());
    let thing = Thing { id: key.word(), ..script().things.swap_remove(0) };
    out.push(Hold { thing, keys: vec![key], item: Some("rules".into()) });
    out
}

/// Nothing was done yet.
pub(crate) fn first() -> Past {
    let mut past = Past::invented(NOW);
    past.book = Some(Arc::default());
    past
}

/// One day, with `picked` in front: `hill`, `night`, `rifle`, `harder`,
/// `bricks`, `menu`, `sound` or `script`.
pub(crate) fn day(picked: &str) -> Past {
    let detail = match picked {
        "hill" => hill(),
        "night" => night(),
        "rifle" => rifle(),
        "harder" => harder(),
        "bricks" => bricks(),
        "menu" => menu(),
        "sound" => sound(),
        "script" => script(),
        _ => Detail::default(),
    };
    past(today(), &[(picked, detail)], picked)
}

/// What an assistant made waits, over work that is not saved.
pub(crate) fn waiting() -> Past {
    past([waits(), unsaved(), today()].concat(), &[("outpost", outpost())], "outpost")
}

/// The same, with what is not saved in front.
pub(crate) fn not_saved() -> Past {
    past([unsaved(), today()].concat(), &[("moon", night())], "moon")
}

/// Three months of work: over six hundred entries.
pub(crate) fn months() -> Past {
    const WORDS: [(&str, Kind, &str); 10] = [
        ("Road widened to the gate", Kind::Level, COAST),
        ("Six trees by the water", Kind::Object, COAST),
        ("Rifle hits harder", Kind::Values, WEAPONS),
        ("Morning light warmer", Kind::Sky, COAST),
        ("Door sounds like steel", Kind::Sound, COAST),
        ("Score limit 25", Kind::Script, "Game types"),
        ("Moss on the steps", Kind::Texture, COAST),
        ("Pistol a little shorter", Kind::Model, WEAPONS),
        ("Settings moved up a row", Kind::Menu, "Menus"),
        ("Crates in the tunnel", Kind::Object, COAST),
    ];
    const WHO: [Who; 5] = [Who::You, Who::You, Who::Assistant, Who::You, Who::Commit];
    let mut entries = today();
    for n in 0..620u64 {
        let (words, kind, package) = WORDS[(n * 7 % 10) as usize];
        let day = 1 + n / 7;
        let ago = day * DAY / MINUTE + n % 7 * 47 + n % 3 * 11;
        let who = WHO[(n % 5) as usize];
        let by = if who == Who::Commit { "Robin".to_owned() } else { String::new() };
        entries.push(Entry { who, by, ..entry(&format!("old-{n}"), ago, words, kind, (n * 5 % 13) as usize + 1, package) });
        if n % 61 == 30 {
            entries.push(point(&format!("point-{n}"), ago + 1, ["Before the new base", "First play test", "Before the import"][(n % 3) as usize], n % 2 == 0));
        }
    }
    past(entries, &[("hill", hill())], "hill")
}

/// Everything as it was after the hill was raised, beside how it is.
pub(crate) fn then() -> Past {
    let then = draw(LAND, &["day", "hill-high", "ruin", "crates-was"]);
    let now = draw(LAND, &["night", "moon-low", "hill-high", "ruin-night"]);
    let detail = Detail {
        things: vec![
            thing("The level", "The sky since", Kind::Level, pictures(Some(then), Some(now)), Vec::new()),
            thing("Rifle", "3 entries since", Kind::Model, { let [was, is] = rifle_pictures(); pictures(Some(was), Some(is)) }, Vec::new()),
        ],
        ..Detail::default()
    };
    let mut past = past(today(), &[("hill", detail)], "hill");
    past.look(Some("hill".into()));
    past
}

/// Three places that going back would change have changed since.
pub(crate) fn clash() -> Past {
    let choice = |words: &str, note: &str, picture: Option<Art>| Choice { words: words.into(), note: note.into(), picture };
    let [short, long] = rifle_pictures();
    let detail = Detail {
        clashes: vec![
            Clash {
                id: "barrel".into(),
                name: "Rifle".into(),
                kind: Kind::Model,
                now: choice("Long barrel, long scope", "You, today at 15:49", Some(long)),
                back: choice("Short barrel, short scope", "As it was at 11:30", Some(short)),
                takes_back: Some(false),
            },
            Clash {
                id: "damage".into(),
                name: "Damage, most".into(),
                kind: Kind::Values,
                now: choice("24", "You, today at 16:06", None),
                back: choice("18", "As it was at 11:30", None),
                takes_back: Some(true),
            },
            Clash {
                id: "burst".into(),
                name: "Shots in a burst".into(),
                kind: Kind::Values,
                now: choice("4", "weapon-tuning, today at 16:18", None),
                back: choice("3", "As it was at 11:30", None),
                takes_back: None,
            },
        ],
        ..rifle()
    };
    let mut past = past(today(), &[("rifle", detail)], "rifle");
    past.page.choosing = true;
    past
}

/// A search over months.
pub(crate) fn found(find: &str) -> Past {
    let mut past = months();
    past.page.filter.find = find.into();
    past
}

/// The ground of a day's first entry, whose pictures are on their way, are
/// the same or can't be had.
pub(crate) fn drawn(drawing: Drawing) -> Past {
    let mut detail = hill();
    for thing in &mut detail.things {
        (thing.sides, thing.drawing) = (Sides::None, drawing.clone());
    }
    past(today(), &[("hill", detail)], "hill")
}

/// Twenty thousand entries, an edit every hour or so.
pub(crate) fn thousands() -> Past {
    let entry = |n: u64| Arc::new(Entry { key: format!("many-{n}"), words: format!("Edit {n}"), at: NOW - n * 4_000_000, package: "Reach BR".into(), edits: 1, ..Entry::default() });
    let mut past = Past::invented(NOW);
    past.book = Some(Arc::new(Book::new((0..20_000).map(entry).collect())));
    past
}

#[test]
fn every_drawing_is_drawn_and_its_two_sides_differ() {
    for (name, detail) in [("hill", hill()), ("night", night()), ("rifle", rifle()), ("bricks", bricks()), ("menu", menu())] {
        let Sides::Pictures { before: Some(before), after: Some(after), .. } = &detail.things[0].sides else { panic!("{name}") };
        assert_eq!(before.rgba.len(), (before.width * before.height * 4) as usize, "{name}");
        assert!(before.rgba.iter().skip(3).step_by(4).all(|a| *a == 255), "{name}: it has holes");
        assert_ne!(before.rgba, after.rgba, "{name}");
    }
}
