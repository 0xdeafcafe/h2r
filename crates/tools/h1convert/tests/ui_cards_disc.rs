//! Each Halo 1 multiplayer map's and campaign level's card (name,
//! description, picture) from Halo 1's `ui.map` on the disc (`$H1_ISO`).

use std::fs::File;
use std::io::{BufReader, Cursor};

use h1map::H1Map;

#[test]
#[ignore = "reads the Halo 1 disc ($H1_ISO)"]
fn every_map_has_its_halo1_card() {
    let h1_iso = std::env::var("H1_ISO").expect("set H1_ISO");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&h1_iso).unwrap())).unwrap();
    let disc = h1map::disc::Disc::open(&mut iso).unwrap();
    let e = disc.map("ui").expect("ui.map").clone();
    let ui = H1Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap();
    let check = |what: &str, c: &h1convert::ui::Card| {
        assert!(!c.name.is_empty() && !c.description.is_empty(), "{what}");
        assert_eq!((c.width, c.height), h1convert::ui::PICTURE, "{what}");
        assert_eq!(c.rgba.len(), (c.width * c.height * 4) as usize);
        // A picture: lit pixels along its right and bottom edges too.
        let lit = |x: u32, y: u32| {
            let at = ((y * c.width + x) * 4) as usize;
            c.rgba[at..at + 3]
                .iter()
                .map(|&v| u32::from(v))
                .sum::<u32>()
                > 24
        };
        assert!(
            (0..c.height).any(|y| lit(c.width - 1, y)),
            "{what}: right edge"
        );
        assert!(
            (0..c.width).any(|x| lit(x, c.height - 1)),
            "{what}: bottom edge"
        );
        assert!(!c.name.contains('\r') && !c.description.contains('\r'));
        eprintln!("{what}: {} / {}", c.name, c.description);
    };
    for m in h1convert::ui::MP_ORDER {
        let c = h1convert::ui::mp_card(&ui, m).unwrap().unwrap();
        check(m, &c);
    }
    assert_eq!(
        h1convert::ui::mp_card(&ui, "bloodgulch")
            .unwrap()
            .unwrap()
            .name,
        "Blood Gulch"
    );
    for l in h1convert::ui::CAMPAIGN_ORDER {
        let c = h1convert::ui::campaign_card(&ui, l).unwrap().unwrap();
        check(l, &c);
    }
    assert_eq!(
        h1convert::ui::campaign_card(&ui, "a10")
            .unwrap()
            .unwrap()
            .name,
        "The Pillar of Autumn"
    );
}
