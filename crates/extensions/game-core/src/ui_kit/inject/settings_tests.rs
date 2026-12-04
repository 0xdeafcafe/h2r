//! Our `sily` tags in an invented `goof`: the pages and settings read back
//! from the built map as the editor's own code reads them.

use std::io::Cursor;

use map::{Map, TagId};
use tags::ui::{self, MapSource, Source};

use super::fixture::{RETAIL_PAGE, RETAIL_SETTING, menu_with_goof};
use super::settings::*;

const GRAVITY: &str = "
page: more-options
page_id: 4096
settings:
  - key: gravity
    number: 4096
    feed: ext.gravity
    title: Gravity
    help: How hard everything falls.
    default: 100
    options:
      - { value: 50, label: \"50%\" }
      - { value: 100, label: \"100%\" }
      - { value: 200, label: \"200%\" }
  - key: grenades
    number: 4097
    feed: ext.unlimited_grenades
    title: Grenades
    default: 0
    options:
      - { value: 0, label: Normal }
      - { value: 1, label: Unlimited }
";

fn docs() -> Vec<SettingsDoc> {
    vec![SettingsDoc::parse("more-options", GRAVITY).unwrap()]
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// The map's metadata, read as the game reads memory: by address, whether
/// or not a tag's payload holds it. The goof's old blocks stay where they
/// were, outside every payload, so a payload-bound reader cannot see them.
struct Meta {
    base: u32,
    bytes: Vec<u8>,
}

impl Meta {
    fn of(map: &mut Map<Cursor<Vec<u8>>>) -> Self {
        let space = map.metadata_space().expect("the map has metadata");
        let bytes = map.read_file_range(space.file_offset, u64::from(space.size)).unwrap();
        Meta { base: space.virtual_base, bytes }
    }

    fn read(&self, address: u32, len: u32) -> &[u8] {
        let at = (address - self.base) as usize;
        &self.bytes[at..at + len as usize]
    }
}

/// `(page id, setting tags)` of each page of the map's `goof`.
fn pages(map: &mut Map<Cursor<Vec<u8>>>) -> Vec<(u32, Vec<TagId>)> {
    let goof = map
        .tags()
        .iter()
        .find(|t| t.group == ui::VARIANT_SETTINGS)
        .unwrap()
        .location
        .unwrap()
        .address;
    let src = Meta::of(map);
    let root = src.read(goof, 0x170).to_vec();
    let (n, pages_at) = (u32_at(&root, 0x18), u32_at(&root, 0x1c));
    let bytes = src.read(pages_at, n * 0x18).to_vec();
    let mut out = Vec::new();
    for page in bytes.chunks_exact(0x18) {
        let (m, refs_at) = (u32_at(page, 8), u32_at(page, 12));
        let refs = src.read(refs_at, m * 8).to_vec();
        out.push((
            u32_at(page, 0),
            refs.chunks_exact(8).map(|r| TagId(u32_at(r, 4))).collect(),
        ));
    }
    out
}

/// A `sily`: its setting number and `(default, value)` of each option.
fn sily(map: &mut Map<Cursor<Vec<u8>>>, id: TagId) -> (u32, Vec<(u32, i32)>) {
    let mut src = MapSource::new(map);
    let at = src.address(id).unwrap();
    let b = src.read(at, 0x24).unwrap().to_vec();
    let (n, opts_at) = (u32_at(&b, 0x1c), u32_at(&b, 0x20));
    let options = src.read(opts_at, n * 0xc).unwrap().to_vec();
    (
        u32_at(&b, 0),
        options
            .chunks_exact(0xc)
            .map(|o| (u32_at(o, 0), u32_at(o, 4) as i32))
            .collect(),
    )
}

#[test]
fn our_sily_is_found_in_an_invented_goof() {
    let built = add_settings(&menu_with_goof(), &docs()).unwrap();
    let mut map = Map::from_reader(Cursor::new(built)).unwrap();
    let walked = check_goof(&mut map).unwrap();
    assert_eq!(
        walked,
        GoofCheck { pages: 2, refs: 3, options: 6, builtins: 1, pairs: 2 }
    );
    let pages = pages(&mut map);
    // Retail's page first, as before; ours after it.
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[0].0, RETAIL_PAGE);
    assert_eq!(sily(&mut map, pages[0].1[0]).0, RETAIL_SETTING);
    assert_eq!(pages[1].0, 4096);
    assert_eq!(pages[1].1.len(), 2);
    let (number, options) = sily(&mut map, pages[1].1[0]);
    assert_eq!(number, 4096);
    assert_eq!(options, vec![(0, 50), (1, 100), (0, 200)]);
    let (number, options) = sily(&mut map, pages[1].1[1]);
    assert_eq!(number, 4097);
    assert_eq!(options, vec![(1, 0), (0, 1)]);
    // The tags are named for the page and the key.
    let names: Vec<String> = map
        .tags()
        .iter()
        .filter(|t| t.name.as_deref().is_some_and(|n| n.starts_with(TAG_DIR)))
        .map(|t| t.name.clone().unwrap())
        .collect();
    assert_eq!(
        names,
        vec![
            tag_name("more-options", "gravity"),
            tag_name("more-options", "grenades")
        ]
    );
}

#[test]
fn the_strings_the_sily_names_have_their_text() {
    let t = texts(&docs());
    assert_eq!(t[&string_name("more-options", "gravity", TextName::Title)], "Gravity");
    assert_eq!(t[&string_name("more-options", "gravity", TextName::Label(2))], "200%");
    assert_eq!(t[&string_name("more-options", "grenades", TextName::Label(1))], "Unlimited");
    // Three labels and title and help for one, two labels for the other.
    assert_eq!(t.len(), 5 + 4);
    assert!(string_name("more-options", "gravity", TextName::Title).starts_with("h2r_more_options_"));
}

#[test]
fn a_page_that_cannot_be_ours_is_a_named_error() {
    let bad = |text: &str| SettingsDoc::parse("more-options", text).unwrap_err();
    assert!(bad(&GRAVITY.replace("number: 4097", "number: 12")).contains("under 4096"));
    assert!(bad(&GRAVITY.replace("number: 4097", "number: 4096")).contains("twice"));
    assert!(bad(&GRAVITY.replace("default: 100", "default: 101")).contains("not an option"));
    assert!(bad(&GRAVITY.replace("page: more-options", "page: other")).contains("file's name"));
    assert!(bad(&GRAVITY.replace("feed: ext.gravity", "fed: x")).contains("unknown field"));
    // Two pages may not share an id or a number.
    let one = SettingsDoc::parse("more-options", GRAVITY).unwrap();
    let mut two = one.clone();
    two.page = "other".into();
    assert!(check_all(&[one.clone(), two.clone()]).unwrap_err().contains("page_id"));
    two.page_id = 8192;
    assert!(check_all(&[one, two]).unwrap_err().contains("number"));
}

/// A list is a repeat of slots: `max` settings of `choices` options, fed
/// by `list.<source>.<slot>`, in the page after the written ones.
#[test]
fn a_list_is_a_repeat_of_slots() {
    let text = format!(
        "{GRAVITY}lists:\n  - key: opt\n    number: 4200\n    source: script_options\n    max: 3\n    choices: 4\n    title: Option\n"
    );
    let doc = SettingsDoc::parse("more-options", &text).unwrap();
    let rows = doc.rows();
    assert_eq!(rows.len(), 5);
    assert_eq!(
        (rows[2].key.as_str(), rows[2].number, rows[2].feed.as_str()),
        ("opt0", 4200, "list.script_options.0")
    );
    assert_eq!(rows[4].options.len(), 4);
    // The file keeps the list as written, not its slots.
    let back = SettingsDoc::parse("more-options", &doc.to_yaml()).unwrap();
    assert_eq!((back.settings.len(), back.lists.len()), (2, 1));
    let refused = |from: &str, to: &str| SettingsDoc::parse("more-options", &text.replace(from, to)).unwrap_err();
    assert!(refused("max: 3", "max: 0").contains("max"));
    assert!(refused("choices: 4", "choices: 17").contains("choices"));
    assert!(refused("number: 4200", "number: 4097").contains("twice"));
    // Every slot is a sily of the page, the written rows first.
    let built = add_settings(&menu_with_goof(), &[doc]).unwrap();
    let mut map = Map::from_reader(Cursor::new(built)).unwrap();
    let page = pages(&mut map).pop().unwrap();
    assert_eq!(page.0, 4096);
    assert_eq!(page.1.len(), 5);
    assert_eq!(sily(&mut map, page.1[2]).0, 4200);
}

/// The goof's old bytes (its old pages' refs blocks and the other blocks
/// its root points at) are read at their old addresses by the editor's
/// loader (`0x149f88`) and the community variants. Once the goof is a
/// block tree the builder must not hand that range to the new `sily` tags.
#[test]
fn the_goofs_old_blocks_are_left_where_they_were() {
    let original = menu_with_goof();
    let mut old_map = Map::from_reader(Cursor::new(original.clone())).unwrap();
    let old_goof = old_map
        .tags()
        .iter()
        .find(|t| t.group == ui::VARIANT_SETTINGS)
        .unwrap()
        .id;
    let set = map::build::TagSet::from_map(&mut old_map).unwrap();
    let Some(map::build::TagPayload::Pinned { address, bytes }) =
        set.tag(old_goof).map(|t| &t.payload)
    else {
        panic!("the goof is pinned in a decomposed map");
    };
    let (address, bytes) = (*address, bytes.clone());

    let built = add_settings(&original, &docs()).unwrap();
    let mut map = Map::from_reader(Cursor::new(built)).unwrap();
    assert_eq!(
        Meta::of(&mut map).read(address, bytes.len() as u32),
        &bytes[..],
        "the old goof range was overwritten"
    );

    // Every sily the pages name is whole and word-aligned.
    let pages = pages(&mut map);
    assert_eq!(pages.len(), 2);
    let ids: Vec<TagId> = pages.iter().flat_map(|p| p.1.clone()).collect();
    assert_eq!(ids.len(), 3);
    for id in ids {
        let mut src = MapSource::new(&mut map);
        let at = src.address(id).expect("a sily has an address");
        assert_eq!(at % 4, 0, "{id:?} at {at:#x}");
        src.read(at, 0x24).expect("a sily reads whole");
        sily(&mut map, id);
    }
}
