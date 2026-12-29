//! Map Review's dark-area checks on invented floors and lightmap pages,
//! and on the invented textured map (`fixture::fixture_with_textured_bsp`).

use super::*;
use scenario_edit::fixture;
use scenario_edit::geometry::WorldPart;

/// A square floor `size` units wide at `z`, two triangles, its lightmap
/// coordinates running 0 to 1 across it, lit by page 0.
fn square(size: f32, z: f32) -> Vec<Floor> {
    let p = |x: f32, y: f32| [x * size, y * size, z];
    let quad = [
        ([0.0, 0.0], [1.0, 0.0], [0.0, 1.0]),
        ([1.0, 0.0], [1.0, 1.0], [0.0, 1.0]),
    ];
    quad.iter()
        .map(|&(a, b, c)| Floor {
            p: [p(a[0], a[1]), p(b[0], b[1]), p(c[0], c[1])],
            uv: [a, b, c],
            page: 0,
            area: size * size / 2.0,
        })
        .collect()
}

/// A page one texel tall whose texels are `row`, left to right.
fn row(row: &[u8]) -> Vec<Option<Luma>> {
    vec![Some(Luma {
        width: row.len(),
        height: 1,
        texels: row.to_vec(),
    })]
}

fn kinds(issues: &[Issue]) -> Vec<&'static str> {
    issues.iter().map(|i| i.kind).collect()
}

#[test]
fn luminance_is_rec709_of_the_palette_colour() {
    assert_eq!(luminance(128, 128, 128), 128);
    assert_eq!(luminance(255, 0, 0), 54);
    assert_eq!(luminance(0, 0, 0), 0);
    let page = Luma::decode_page(2, 1, &[0, 0, 0, 255, 255, 255, 255, 255]);
    assert_eq!(page.texels, vec![0, 255]);
}

#[test]
fn a_page_is_read_nearest_and_clamped() {
    let page = Luma {
        width: 4,
        height: 1,
        texels: vec![0, 51, 102, 255],
    };
    assert_eq!(page.at([0.0, 0.5]), Some(0.0));
    assert_eq!(page.at([0.3, 0.5]), Some(0.2));
    assert_eq!(page.at([1.0, 0.5]), Some(1.0));
    assert_eq!(page.at([-4.0, 9.0]), Some(0.0));
    assert_eq!(page.at([f32::NAN, 0.5]), None);
}

#[test]
fn an_evenly_lit_level_has_no_dark_findings() {
    let floors = square(20.0, 0.0);
    let issues = assess(&floors, &row(&[128]), &[(0, [10.0, 10.0, 0.1])]).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
}

#[test]
fn a_dark_corner_is_one_patch_with_a_floor_point_and_its_numbers() {
    // The left quarter (x under 5) of a 20-unit floor is dark.
    let floors = square(20.0, 0.0);
    let issues = assess(
        &floors,
        &row(&[5, 128, 128, 128]),
        &[(2, [15.0, 10.0, 0.1])],
    )
    .unwrap();
    assert_eq!(kinds(&issues), ["dark"], "{issues:?}");
    let i = &issues[0];
    let at = i.at.unwrap();
    assert!(
        at[0] < 5.0 && (0.0..=20.0).contains(&at[1]) && at[2] == 0.0,
        "{at:?}"
    );
    // The dark quarter is 100 square units; the cells across its edge
    // average out lit, so the patch is a little smaller.
    let area: f32 = i
        .message
        .split("about ")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!((70.0..=100.0).contains(&area), "{}", i.message);
    assert!(i.message.contains("luminance 0.020"), "{}", i.message);
    assert!(i.message.contains("median 0.502"), "{}", i.message);
    assert!(i.message.contains("from start 2"), "{}", i.message);
}

#[test]
fn a_start_on_dark_floor_is_reported_and_one_on_lit_floor_is_not() {
    let floors = square(20.0, 0.0);
    let starts = [(3, [2.0, 10.0, 0.1]), (4, [15.0, 10.0, 0.1])];
    let issues = assess(&floors, &row(&[5, 128, 128, 128]), &starts).unwrap();
    let start: Vec<_> = issues
        .iter()
        .filter(|i| i.message.starts_with("start"))
        .collect();
    assert_eq!(start.len(), 1, "{issues:?}");
    assert!(
        start[0].message.starts_with("start 3 stands on dark floor"),
        "{}",
        start[0].message
    );
    let at = start[0].at.unwrap();
    assert!(dist(at, [2.0, 10.0, 0.0]) < 1e-4, "{at:?}");
}

#[test]
fn a_start_with_no_floor_in_reach_is_named_unmeasured_not_dark() {
    let floors = square(20.0, 0.0);
    // Far over the floor, and off its edge.
    let starts = [(7, [10.0, 10.0, DROP + 1.0]), (8, [40.0, 40.0, 0.1])];
    let issues = assess(&floors, &row(&[128]), &starts).unwrap();
    assert_eq!(kinds(&issues), ["lighting"], "{issues:?}");
    assert!(
        issues[0].message.contains("under start 7, 8"),
        "{}",
        issues[0].message
    );
}

#[test]
fn the_highest_floor_in_reach_is_the_starts() {
    // A dark ground floor with a wider lit floor 1.5 units over it (the
    // level's median is the lit one's).
    let mut floors = square(20.0, 0.0);
    floors.extend(
        square(40.0, 1.5)
            .into_iter()
            .map(|f| Floor { page: 1, ..f }),
    );
    let mut pages = row(&[5]);
    pages.extend(row(&[128]));
    let issues = assess(
        &floors,
        &pages,
        &[(0, [10.0, 10.0, 1.6]), (1, [10.0, 10.0, 0.1])],
    )
    .unwrap();
    let starts: Vec<_> = issues
        .iter()
        .filter(|i| i.message.starts_with("start"))
        .collect();
    // Only the start on the ground floor stands in the dark: the one
    // upstairs is not judged by the floor under its own.
    assert_eq!(starts.len(), 1, "{issues:?}");
    assert!(
        starts[0].message.starts_with("start 1 "),
        "{}",
        starts[0].message
    );
}

#[test]
fn a_dark_patch_far_from_every_start_may_be_out_of_play() {
    let floors = square(100.0, 0.0);
    let issues = assess(
        &floors,
        &row(&[5, 128, 128, 128, 128, 128, 128, 128]),
        &[(0, [95.0, 95.0, 0.1])],
    )
    .unwrap();
    let patch = issues
        .iter()
        .find(|i| i.message.starts_with("dark floor"))
        .unwrap();
    assert!(
        patch.message.contains("may be out of play"),
        "{}",
        patch.message
    );
}

#[test]
fn small_dark_specks_are_not_reported() {
    // One dark texel of 64 is a 0.6-unit strip: under the least patch.
    let floors = square(40.0, 0.0);
    let mut texels = vec![128u8; 64];
    texels[30] = 0;
    let issues = assess(&floors, &row(&texels), &[]).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
}

#[test]
fn an_all_dark_level_says_so_and_judges_patches_against_its_median() {
    let floors = square(20.0, 0.0);
    let issues = assess(&floors, &row(&[10]), &[]).unwrap();
    assert_eq!(kinds(&issues), ["dark"], "{issues:?}");
    assert!(
        issues[0].message.contains("dark overall"),
        "{}",
        issues[0].message
    );
    assert_eq!(issues[0].at, None);
}

#[test]
fn sampling_is_bounded_on_a_huge_level() {
    let floors = square(2_000.0, 0.0);
    let refs: Vec<&Floor> = floors.iter().collect();
    let total: f32 = floors.iter().map(|f| f.area).sum();
    let density = DENSITY.min(MAX_SAMPLES as f32 / total);
    let samples = sample(&refs, &row(&[128]), density);
    assert!(
        samples.len() <= MAX_SAMPLES && samples.len() > MAX_SAMPLES * 9 / 10,
        "{}",
        samples.len()
    );
    // And the same points each run.
    let again = sample(&refs, &row(&[128]), density);
    assert_eq!(samples.len(), again.len());
    assert_eq!(samples[1234].at, again[1234].at);
}

#[test]
fn no_decoded_page_is_an_error_not_a_clean_bill() {
    let floors = square(20.0, 0.0);
    assert!(assess(&floors, &[None], &[]).is_err());
    assert!(assess(&[], &row(&[128]), &[]).is_err());
}

#[test]
fn floors_are_the_lit_walkable_opaque_triangles() {
    let lm = LightmapRef {
        pages: 0,
        page: 0,
        palette: Some(0),
    };
    let part = |positions: Vec<Vec3>, lightmap: Option<LightmapRef>, transparent: bool| WorldPart {
        transparent,
        lightmap_uvs: vec![[0.0, 0.0]; positions.len()],
        positions,
        tris: vec![[0, 1, 2]],
        lightmap,
        ..WorldPart::default()
    };
    let up = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let down = vec![[0.0, 0.0, 3.0], [0.0, 1.0, 3.0], [1.0, 0.0, 3.0]];
    let wall = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
    let other = LightmapRef { page: 1, ..lm };
    let lit = LitWorld {
        parts: vec![
            part(up.clone(), Some(lm), false),
            part(down, Some(lm), false),
            part(wall, Some(lm), false),
            part(up.clone(), Some(lm), true),
            part(up.clone(), None, false),
            part(up, Some(other), false),
        ],
        ..LitWorld::default()
    };
    let (floors, keys) = floors(&lit);
    assert_eq!(floors.len(), 2);
    assert_eq!(keys, vec![lm, other]);
    assert_eq!((floors[0].page, floors[1].page), (0, 1));
    assert!((floors[0].area - 0.5).abs() < 1e-6);
}

/// The textured fixture map in a fresh directory, its page colour set.
fn textured(tag: &str, colour: u32) -> (MapSource, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("h2s-light-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut bytes = fixture::fixture_with_textured_bsp();
    // Palette 0, entry 1: every texel of the page.
    let entry = fixture::META_FILE + fixture::TEX_LTMP + 0x200 + 4;
    assert_eq!(
        &bytes[entry..entry + 4],
        &fixture::TEX_PAGE_COLOR.to_le_bytes()
    );
    bytes[entry..entry + 4].copy_from_slice(&colour.to_le_bytes());
    let path = dir.join("textured.map");
    std::fs::write(&path, bytes).unwrap();
    (MapSource::file(path), dir)
}

#[test]
fn the_fixture_maps_lit_floor_reads_through_its_page() {
    let (source, dir) = textured("lit", fixture::TEX_PAGE_COLOR);
    let mut map = source.open().unwrap();
    let mut raw = geometry::RawFiles::open(&source).unwrap();
    let lit = geometry::world_parts_lit(&mut map, &mut raw).unwrap();
    let (floors, keys) = floors(&lit);
    assert_eq!(floors.len(), 2);
    let (pages, failed) = decode_pages(&mut map, &source, &lit, &keys);
    assert_eq!(failed, 0);
    // 0x80 grey, read at the floor's lightmap coordinates (one half).
    let luma = pages[0].as_ref().unwrap().at(floors[0].uv[0]).unwrap();
    assert!((luma - 128.0 / 255.0).abs() < 1e-6, "{luma}");
    let half = fixture::TEX_FLOOR / 2.0;
    let issues = assess(&floors, &pages, &[(0, [half, half, 0.1])]).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    assert!(scan(&source, &[(0, [half, half, 0.1])]).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_fixture_map_with_a_black_lightmap_is_dark_overall() {
    let (source, dir) = textured("dark", 0xff04_0404);
    let mut map = source.open().unwrap();
    let mut raw = geometry::RawFiles::open(&source).unwrap();
    let lit = geometry::world_parts_lit(&mut map, &mut raw).unwrap();
    let (floors, keys) = floors(&lit);
    let (pages, _) = decode_pages(&mut map, &source, &lit, &keys);
    let half = fixture::TEX_FLOOR / 2.0;
    let issues = assess(&floors, &pages, &[(5, [half, half, 0.1])]).unwrap();
    // Dark overall. Judged against that median, the evenly dark floor and
    // its start are not darker than the rest.
    assert_eq!(kinds(&issues), ["dark"], "{issues:?}");
    assert!(issues[0].message.contains("dark overall"), "{issues:?}");
    assert_eq!(
        scan(&source, &[(5, [half, half, 0.1])]).unwrap().len(),
        issues.len()
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_map_with_no_structure_is_an_error() {
    let dir = std::env::temp_dir().join(format!("h2s-light-none-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("plain.map");
    std::fs::write(&path, fixture::fixture()).unwrap();
    let err = scan(&MapSource::file(path), &[]).unwrap_err();
    assert!(
        err.contains("no structure BSP") || err.contains("no lightmapped floor"),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(dir);
}
