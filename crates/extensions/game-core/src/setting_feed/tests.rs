//! The feed over a record and a store: what the page writes, the record
//! and `h2 settings` read back, and the shipped page's rows.

use settings::{Store, Value};
use variants::record::{GameType, GameVariant};

use super::*;
use crate::ui_kit::inject::{fixture::menu_with_goof, settings as inject};

#[allow(non_snake_case)]
fn MORE_OPTIONS() -> &'static str {
    crate::ui_kit::data::docs::page("more-options")
}

const STORE_PAGE: &str = "
page: video
page_id: 4200
settings:
  - key: fov
    number: 4200
    feed: store.graphics.fov
    title: Field of View
    default: 70
    options:
      - { value: 70, label: \"70\" }
      - { value: 90, label: \"90\" }
  - key: copy
    number: 4201
    feed: store.coop.join_in_progress
    title: Join in progress
    default: 1
    options:
      - { value: 0, label: \"Off\" }
      - { value: 1, label: \"On\" }
";

fn feed() -> Feed {
    Feed::from_files([("more-options", MORE_OPTIONS()), ("video", STORE_PAGE)]).unwrap()
}

fn record() -> [u8; RECORD_SIZE] {
    GameVariant::stock(GameType::Slayer).unwrap().to_bytes()
}

fn store() -> Store {
    Store::defaults(&crate::setting_defs::defs())
}

fn number(feed: &Feed, key: &str) -> u32 {
    feed.rows()
        .find(|(_, r)| r.doc.key == key)
        .map(|(n, _)| n)
        .unwrap_or_else(|| panic!("no row {key}"))
}

#[test]
fn a_value_set_through_the_feed_is_the_records_and_reads_back() {
    let (feed, store) = (feed(), store());
    let mut bytes = record();
    let gravity = number(&feed, "gravity");
    assert_eq!(feed.get(gravity, &bytes, &store), Some(100));
    feed.set(gravity, 50, &mut bytes, &store).unwrap();
    feed.set(number(&feed, "grenades"), 1, &mut bytes, &store).unwrap();
    // The record's own reading of the block agrees.
    let v = GameVariant::from_bytes(&bytes).unwrap();
    let e = v.ext();
    assert_eq!((e.gravity, e.unlimited_grenades, e.damage), (50, true, 100));
    assert_eq!(feed.get(gravity, &bytes, &store), Some(50));
    assert_eq!(feed.get(number(&feed, "grenades"), &bytes, &store), Some(1));
    // Back to the game's own rules clears the block again.
    feed.set(gravity, 100, &mut bytes, &store).unwrap();
    feed.set(number(&feed, "grenades"), 0, &mut bytes, &store).unwrap();
    assert_eq!(bytes, record());
}

/// The match's light is three fields of the block; a value it cannot hold
/// changes nothing.
#[test]
fn the_time_of_day_is_fed_from_the_block() {
    let (feed, store) = (feed(), store());
    let mut bytes = record();
    let hour = number(&feed, "time-of-day");
    assert_eq!(feed.get(hour, &bytes, &store), Some(0));
    feed.set(hour, 19, &mut bytes, &store).unwrap();
    feed.set(number(&feed, "moving-sun"), 1, &mut bytes, &store).unwrap();
    feed.set(number(&feed, "day-length"), 10, &mut bytes, &store).unwrap();
    let e = GameVariant::from_bytes(&bytes).unwrap().ext();
    assert_eq!((e.time_of_day, e.day_night, e.day_length), (19, true, 10));
    let held = bytes.clone();
    assert!(feed.set(hour, 25, &mut bytes, &store).is_err());
    assert!(Field::TimeOfDay.set(&mut Ext::default(), 25).unwrap_err().contains("out of range"));
    assert!(Field::DayLength.set(&mut Ext::default(), 300).unwrap_err().contains("does not fit"));
    assert!(Field::DayNight.set(&mut Ext::default(), 2).is_err());
    assert_eq!(bytes, held);
}

#[test]
fn a_value_set_through_the_feed_is_what_h2_settings_reads() {
    let (feed, store) = (feed(), store());
    let mut bytes = record();
    let fov = number(&feed, "fov");
    assert_eq!(feed.get(fov, &bytes, &store), Some(70));
    feed.set(fov, 90, &mut bytes, &store).unwrap();
    // `h2 settings get` prints the value the store holds for the row.
    assert_eq!(store.get("graphics.fov"), Some(Value::Int(90)));
    assert_eq!(feed.get(fov, &bytes, &store), Some(90));
    // A store row never touches the record.
    assert_eq!(bytes, record());
    // A setting changed the other way (`h2 settings set`) is what the page reads.
    store.set("graphics.fov", Value::Int(70)).unwrap();
    assert_eq!(feed.get(fov, &bytes, &store), Some(70));
    let copy = number(&feed, "copy");
    feed.set(copy, 0, &mut bytes, &store).unwrap();
    // A live setting takes effect at once: saved, shown and in effect agree.
    let state = store.state("coop.join_in_progress").unwrap();
    assert_eq!((state.saved, state.shown, state.value), (Value::Bool(false), Value::Bool(false), Value::Bool(false)));
    assert_eq!(feed.get(copy, &bytes, &store), Some(0));
}

#[test]
fn a_value_the_row_does_not_offer_changes_nothing() {
    let (feed, store) = (feed(), store());
    let mut bytes = record();
    let gravity = number(&feed, "gravity");
    assert!(feed.set(gravity, 60, &mut bytes, &store).unwrap_err().contains("not one of"));
    assert_eq!(bytes, record());
    assert!(feed.set(4, 1, &mut bytes, &store).unwrap_err().contains("not ours"));
    assert_eq!(feed.get(4, &bytes, &store), None);
    assert!(!feed.owns(4) && feed.owns(gravity));
    // A short record is a named error, not a panic.
    assert!(feed.set(gravity, 50, &mut [0u8; 8], &store).is_err());
    // A feed that is nothing is refused when the pages load.
    let bad = STORE_PAGE.replace("store.graphics.fov", "ext.nothing");
    assert!(Feed::from_files([("video", bad.as_str())]).unwrap_err().contains("no extension field"));
    let bad = STORE_PAGE.replace("store.graphics.fov", "fov");
    assert!(Feed::from_files([("video", bad.as_str())]).unwrap_err().contains("ext.<field>"));
    // A store key the store lacks is named at the set.
    let missing = STORE_PAGE.replace("graphics.fov", "graphics.nothing");
    let other = Feed::from_files([("video", missing.as_str())]).unwrap();
    assert!(other.set(4200, 90, &mut record(), &store).unwrap_err().contains("no setting"));
}

/// The shipped page: every row's feed is real, its default is what the
/// record holds when nothing is set, and every option is accepted and
/// read back.
#[test]
fn the_shipped_more_options_page_feeds_the_record() {
    let feed = Feed::from_files([("more-options", MORE_OPTIONS())]).unwrap();
    let store = store();
    let (lists, rows): (Vec<_>, Vec<_>) = feed
        .rows()
        .partition(|(_, r)| matches!(r.source, Source::List { .. }));
    // Gravity, grenades, teams, four scales, two weapons, the hour, the
    // moving sun and its day; the list's slots apart.
    assert_eq!(rows.len(), 12);
    assert_eq!(lists.len(), 32);
    for (n, row) in rows {
        let mut bytes = record();
        if !matches!(row.source, Source::Record(_)) {
            assert_eq!(
                feed.get(n, &bytes, &store),
                Some(row.doc.default),
                "{}: the default is the game's own",
                row.doc.key
            );
        }
        for o in &row.doc.options {
            feed.set(n, o.value, &mut bytes, &store)
                .unwrap_or_else(|e| panic!("{}: {}: {e}", row.doc.key, o.value));
            assert_eq!(feed.get(n, &bytes, &store), Some(o.value), "{}", row.doc.key);
            // Whatever it holds, the record still reads and passes its own check.
            let v = GameVariant::from_bytes(&bytes).unwrap();
            assert_eq!(v.ext().out_of_range(), None, "{}", row.doc.key);
        }
    }
}

/// The page's rows come from the `goof`: the shipped page built into an
/// invented one lists every row, in order, with the options the feed offers.
#[test]
fn the_pages_rows_come_from_the_goof() {
    let doc = inject::SettingsDoc::parse("more-options", MORE_OPTIONS()).unwrap();
    let built = inject::add_settings(&menu_with_goof(), std::slice::from_ref(&doc)).unwrap();
    let mut built_map = map::Map::from_reader(std::io::Cursor::new(built)).unwrap();
    let names: Vec<String> = built_map
        .tags()
        .iter()
        .filter_map(|t| t.name.clone())
        .filter(|n| n.starts_with(inject::TAG_DIR))
        .collect();
    let feed = Feed::new(std::slice::from_ref(&doc)).unwrap();
    assert_eq!(names.len(), feed.rows().count());
    for (_, row) in feed.rows() {
        assert!(names.contains(&inject::tag_name("more-options", &row.doc.key)));
    }
    assert!(built_map.validate_checksum().is_ok());
}

const SCRIPT: [u8; 8] = *b"scriptid";

fn option(label: &str, kind: crate::variant_page::OptionKind, lo: i32, hi: i32, offset: u32, bits: u32) -> crate::variant_page::OptionRow {
    crate::variant_page::OptionRow {
        label: label.into(),
        description: format!("{label} help"),
        kind,
        lo,
        hi,
        offset,
        bits,
    }
}

/// A record whose block names the rules script `SCRIPT`, and a list over
/// two invented options of it.
fn scripted() -> ([u8; RECORD_SIZE], Feed) {
    use crate::variant_page::OptionKind;
    let mut e = Ext::default();
    e.script = ext::Script {
        mode: ext::Mode::Rules,
        prefix: SCRIPT,
        options: 0,
    };
    let mut bytes = record();
    bytes[ext::AT..ext::AT + ext::LEN].copy_from_slice(&e.encode());
    let list = lists::ScriptOptions::with(Arc::new(|p| {
        (p == SCRIPT).then(|| {
            vec![
                option("Lives", OptionKind::Int, 1, 3, 0, 2),
                option("Mode", OptionKind::Enum(vec!["A".into(), "B".into()]), 0, 1, 2, 1),
            ]
        })
    }));
    (bytes, feed().with_list(Arc::new(list)))
}

/// The list data point: slots of the shipped page answer from the script's
/// options in the record, and a step keeps every other bit.
#[test]
fn a_list_slot_is_a_row_of_the_scripts_options() {
    let (mut bytes, feed) = scripted();
    let store = store();
    let first = number(&feed, "script-option0");
    let second = number(&feed, "script-option1");
    let rows = feed.list_rows("script_options", &bytes);
    assert_eq!(rows.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["Lives", "Mode"]);
    assert_eq!(rows[0].choices, ["1", "2", "3"]);
    assert_eq!(feed.get(first, &bytes, &store), Some(0));
    feed.set(first, 2, &mut bytes, &store).unwrap();
    feed.set(second, 1, &mut bytes, &store).unwrap();
    assert_eq!(feed.get(first, &bytes, &store), Some(2));
    assert_eq!(feed.get(second, &bytes, &store), Some(1));
    let e = GameVariant::from_bytes(&bytes).unwrap().ext();
    assert_eq!(e.script.options, 0b1_10);
    assert_eq!((e.script.mode, e.script.prefix), (ext::Mode::Rules, SCRIPT));
    // A slot past the script's rows has no value and refuses a set.
    let third = number(&feed, "script-option2");
    assert_eq!(feed.get(third, &bytes, &store), None);
    assert!(feed.set(third, 0, &mut bytes, &store).is_err());
    // A record with no script has no rows.
    assert!(feed.list_rows("script_options", &record()).is_empty());
}

#[allow(non_snake_case)]
fn GRAPHICS() -> &'static str {
    crate::ui_kit::data::docs::page("graphics")
}

fn graphics_store() -> Arc<Store> {
    let s = Arc::new(Store::defaults(&crate::setting_defs::defs()));
    crate::graphics_options::install(&s);
    s
}

/// The Graphics page: its rows are the store's Graphics settings, in the
/// page's order with the preset first, every offered value is one the
/// setting holds, and the page, the store and `h2 settings get` (the
/// store's value) agree.
#[test]
fn the_graphics_page_and_the_store_agree_for_every_row() {
    use crate::graphics_options::{DEFS, PRESET};
    let guest_pages = Feed::from_files(guest::pages()).unwrap();
    let feed = Feed::from_files([("graphics", GRAPHICS())]).unwrap();
    let store = graphics_store();
    let doc = inject::SettingsDoc::parse("graphics", GRAPHICS()).unwrap();
    assert_eq!(doc.page_id, crate::video_screen::GRAPHICS_PAGE);
    assert_eq!(doc.settings[0].feed, format!("store.{}", PRESET.key), "the preset is first");
    assert_eq!(doc.settings.len(), DEFS.len());
    assert!(guest_pages.rows().count() > feed.rows().count(), "the page ships beside More Options");
    for def in DEFS {
        let (n, row) = feed
            .rows()
            .find(|(_, r)| r.source == Source::Store(def.key.into()))
            .unwrap_or_else(|| panic!("no row for {}", def.key));
        assert_eq!(row.doc.title, def.label, "{}", def.key);
        assert_eq!(i64::from(row.doc.default), def.default.as_int().unwrap(), "{}", def.key);
        assert!(!row.doc.help.is_empty());
        for o in &row.doc.options {
            assert!(def.check(settings::Value::Int(o.value.into())).is_ok(), "{}: {}", def.key, o.value);
            feed.set(n, o.value, &mut record(), &store).unwrap();
            let held = store.get(def.key).unwrap().as_int().unwrap();
            assert_eq!(feed.get(n, &record(), &store), Some(held as i32), "{}", def.key);
        }
    }
}

/// Dynamic completes the Enhanced preset. Choosing Retail writes every row.
#[test]
fn the_preset_follows_the_rows_through_the_feed() {
    use crate::graphics_options::{ENHANCED, LIGHTING, PRESET, ROWS};
    let feed = Feed::from_files([("graphics", GRAPHICS())]).unwrap();
    let store = graphics_store();
    let preset = number(&feed, "preset");
    let lighting = number(&feed, "lighting");
    assert_eq!(feed.get(preset, &record(), &store), Some(2)); // Glamour starts On
    store.set(LIGHTING.key, Value::Int(2)).unwrap();
    assert_eq!(feed.get(lighting, &record(), &store), Some(2));
    assert_eq!(feed.get(preset, &record(), &store), Some(1), "Dynamic with the other defaults is Enhanced");
    feed.set(preset, 0, &mut record(), &store).unwrap();
    assert_eq!(feed.get(lighting, &record(), &store), Some(0), "Retail writes every row");
    assert_eq!(feed.get(preset, &record(), &store), Some(0));
    // Enhanced writes all rows.
    store.set(PRESET.key, Value::Int(1)).unwrap();
    for ((_, def), v) in ROWS.iter().zip(ENHANCED) {
        assert_eq!(store.get(def.key), Some(Value::Int(v)), "{}", def.key);
    }
    assert_eq!(feed.get(preset, &record(), &store), Some(1));
}
