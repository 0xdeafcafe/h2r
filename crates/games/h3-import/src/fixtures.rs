//! Synthetic disc headers for importer and host tests.

/// A Halo 3 cache header (`head`, version 11, `foot`) of map type `kind`
/// (`+0x13c`): what the disc listing reads of each map.
pub fn h3_header(kind: i16) -> Vec<u8> {
    let mut h = vec![0u8; 0x3000];
    h[..4].copy_from_slice(b"head");
    h[4..8].copy_from_slice(&11u32.to_be_bytes());
    h[0x13c..0x13e].copy_from_slice(&kind.to_be_bytes());
    h[0x2ffc..].copy_from_slice(b"foot");
    h
}

/// An XDVDFS image with `default.xex` and `maps/` holding `files`, each at
/// its own sectors.
pub fn fixture_disc(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    use h1_map::testing::{SECTOR, table};
    // Sector 33 is the root, 34 `maps/`, the files from 35.
    let mut next = 35u32;
    let mut writes: Vec<(u32, Vec<u8>)> = Vec::new();
    let mut items = Vec::new();
    for (name, bytes) in files {
        items.push((name.as_str(), next, bytes.len() as u32, false));
        writes.push((next, bytes.clone()));
        next += bytes.len().div_ceil(SECTOR).max(1) as u32;
    }
    let xex = next;
    writes.push((xex, vec![7; 16]));
    next += 1;
    writes.push((34, table(&items)));
    writes.push((
        33,
        table(&[
            ("default.xex", xex, 16, false),
            ("maps", 34, SECTOR as u32, true),
        ]),
    ));
    let mut img = vec![0u8; next as usize * SECTOR];
    let vd = 32 * SECTOR;
    img[vd..vd + 20].copy_from_slice(b"MICROSOFT*XBOX*MEDIA");
    img[vd + 20..vd + 24].copy_from_slice(&33u32.to_le_bytes());
    img[vd + 24..vd + 28].copy_from_slice(&(SECTOR as u32).to_le_bytes());
    for (s, b) in writes {
        let at = s as usize * SECTOR;
        img[at..at + b.len()].copy_from_slice(&b);
    }
    img
}

/// The eleven multiplayer maps of the retail Halo 3 disc, by stem: the
/// `maps/*.map` whose header's map type is 1.
pub const RETAIL_MULTIPLAYER: [&str; 11] = [
    "chill",
    "construct",
    "cyberdyne",
    "deadlock",
    "guardian",
    "isolation",
    "riverworld",
    "salvation",
    "shrine",
    "snowbound",
    "zanzibar",
];

/// The nine campaign missions with player insertions, in story order.
pub const RETAIL_MISSIONS: [&str; 9] = [
    "010_jungle", "020_base", "030_outskirts", "040_voi", "050_floodvoi",
    "070_waste", "100_citadel", "110_hc", "120_halo",
];

/// The two campaign levels that hold only a film, in story order: before
/// the nine missions and after them.
pub const RETAIL_FILMS: [&str; 2] = ["005_intro", "130_epilogue"];

/// Every map of the retail disc that imports, in the import's order.
pub fn retail_maps() -> Vec<&'static str> {
    [RETAIL_MULTIPLAYER.as_slice(), RETAIL_MISSIONS.as_slice(), RETAIL_FILMS.as_slice()].concat()
}

/// The retail disc's `maps/` as its headers type it: campaign levels (0),
/// the multiplayer maps (1), `mainmenu` (2), `shared` (3), `campaign` (4);
/// and two files that are no map.
pub fn retail_listing() -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = [
        ("campaign.map", h3_header(4)),
        ("mainmenu.map", h3_header(2)),
        ("shared.map", h3_header(3)),
        // Not a cache file: its header does not read, so it is no map.
        ("broken.map", vec![0; 64]),
        ("readme.txt", b"not a map".to_vec()),
    ]
    .into_iter()
    .map(|(n, b)| (n.to_owned(), b))
    .collect();
    files.extend(RETAIL_MISSIONS.iter().chain(&RETAIL_FILMS).rev().map(|m| (format!("{m}.map"), h3_header(0))));
    files.extend(
        RETAIL_MULTIPLAYER
            .iter()
            .map(|m| (format!("{m}.map"), h3_header(1))),
    );
    files
}
