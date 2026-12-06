//! Each Halo 1 multiplayer map's and campaign level's card (name,
//! description) from Halo 1's `ui.map` on the disc (`$H1_ISO`).

use std::fs::File;
use std::io::{BufReader, Cursor};

use h1_map::H1Map;

#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn every_map_has_its_halo1_card() {
    let h1_iso = std::env::var("H1_ISO").expect("set H1_ISO");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&h1_iso).unwrap())).unwrap();
    let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    let e = disc.map("ui").expect("ui.map").clone();
    let ui = H1Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap().with_bump_palette(disc.bump_palette.clone().ok());
    let check = |what: &str, c: &h1_convert::ui::Card| {
        assert!(!c.name.is_empty() && !c.description.is_empty(), "{what}");
        assert!(!c.name.contains('\r') && !c.description.contains('\r'));
        eprintln!("{what}: {} / {}", c.name, c.description);
    };
    for m in h1_convert::ui::MP_ORDER {
        let c = h1_convert::ui::mp_card(&ui, m).unwrap().unwrap();
        check(m, &c);
    }
    assert_eq!(
        h1_convert::ui::mp_card(&ui, "bloodgulch")
            .unwrap()
            .unwrap()
            .name,
        "Blood Gulch"
    );
    for l in h1_convert::ui::CAMPAIGN_ORDER {
        let c = h1_convert::ui::campaign_card(&ui, l).unwrap().unwrap();
        check(l, &c);
    }
    assert_eq!(
        h1_convert::ui::campaign_card(&ui, "a10")
            .unwrap()
            .unwrap()
            .name,
        "The Pillar of Autumn"
    );
}
