//! Rain, snow and ash laid in levels of the disc as a package's build lays them
//! (docs/apps/studio/weather.md), read back from the built file. Writes no map.
//!
//! ```sh
//! NEXTEST_SUCCESS_OUTPUT=immediate H2_TAGS=<data>/tags cargo xtask test -p workspace --disc -E 'test(weather_on_disc)'
//! ```

// The tag definitions for these tests (`tags::defs::install`).
tag_defs_data::install_for_tests!();

use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, ensure};
use content::package::{Lock, Manifest, Package};
use content_hash::Sha256;
use level_weather::Kind;
use map::{FourCC, Map, TagId};
use tags::decorators::read_bsp;
use tags::geometry::TagView;
use workspace::{Loaded, Target};

/// The levels looked at: small and large, with roofs and without, one with
/// rain of its own (warlock) and one with snow (lockout).
const LEVELS: [&str; 7] = ["coagulation", "ascension", "zanzibar", "headlong", "warlock", "lockout", "03b_newmombasa"];

/// What a built level has.
#[derive(Debug, Default)]
struct Has {
    weather: Vec<String>,
    wet: usize,
    clusters: usize,
    dry: usize,
}

#[test]
#[ignore = "needs the tag tree of the owner's disc (H2_TAGS)"]
fn weather_on_disc() {
    let tree = PathBuf::from(std::env::var("H2_TAGS").expect("H2_TAGS is the tag tree"));
    for name in LEVELS {
        for kind in [Kind::Rain, Kind::Snow, Kind::Ash] {
            lays(&tree, name, kind).unwrap_or_else(|why| panic!("{name}: {why:#}"));
        }
    }
}

fn lays(tree: &Path, name: &str, kind: Kind) -> anyhow::Result<()> {
    let mut file = Vec::new();
    tags::repo::StoreFile::open(tree, name)?.read_to_end(&mut file)?;
    let mut sky = sky_edit::Sky::default();
    let fall = match kind {
        Kind::Rain => &mut sky.weather.rain,
        Kind::Snow => &mut sky.weather.snow,
        Kind::Ash => &mut sky.weather.ash,
    };
    fall.amount = 0.6.into();
    let source = format!("{name}.weather.json");
    let text = serde_json::to_vec(&sky)?;
    let manifest = format!("[package]\nformat = 1\nid = \"rain\"\nname = \"Rain\"\n\n[[item]]\nkind = \"skybox\"\nsource = \"{source}\"\nmaps = [\"{name}\"]\n");
    let manifest = Manifest::from_toml(&manifest).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let lock = Lock::new([(source.clone(), Sha256::of(&text))].into());
    let package = Package::new(manifest, lock).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let loaded = Loaded { package, files: [(source, text)].into() };
    let target = Target { name, scope: workspace::scope_of_bytes(&file).context("no map")? };
    let before = show("before", &file)?;
    let counted = workspace::dry_places(&mut Map::from_reader(Cursor::new(&file[..]))?, &sky.weather.dry).map_err(anyhow::Error::msg)?;
    let began = Instant::now();
    let built = workspace::build_map_settled(&file[..], &[loaded], &target, &["rain".to_owned()].into(), Some(&mut workspace::assets::Takes(tree.to_owned())));
    let built = built.map_err(anyhow::Error::msg)?;
    println!("built in {:.1} s, {} bytes over {}", began.elapsed().as_secs_f32(), built.bytes.len(), file.len());
    for said in built.report.notes.iter().chain(&built.report.skipped) {
        println!("  {said}");
    }
    let after = show("after", &built.bytes)?;
    ensure!(built.report.skipped.is_empty(), "{:?}", built.report.skipped);
    ensure!(before.len() == after.len(), "it has as many structures as before");
    ensure!(after.iter().any(|has| has.wet > 0), "it falls somewhere");
    let dry: usize = after.iter().filter(|has| has.wet > 0).map(|has| has.dry).sum();
    ensure!(counted == dry, "Studio says {counted} dry places and the build has {dry}");
    for (was, now) in before.iter().zip(&after) {
        ensure!(now.clusters == was.clusters, "it has the clusters it had");
        ensure!(now.dry <= 32, "the game reads 32 at the most, and it has {}", now.dry);
        ensure!(was.wet == 0 || now.wet == was.wet, "its own weather stays where it was");
        ensure!(now.wet == 0 || now.weather.len() == was.weather.len() + 1, "{:?} over {:?}", now.weather, was.weather);
    }
    Ok(())
}

/// The weather of each of a map's structures, printed too.
fn show(when: &str, file: &[u8]) -> anyhow::Result<Vec<Has>> {
    let mut map = Map::from_reader(Cursor::new(file))?;
    let structures: Vec<TagId> = map.tags().iter().filter(|t| t.group == FourCC(*b"sbsp")).map(|t| t.id).collect();
    let space = map.metadata_space().context("no metadata")?;
    let more = map.read_file_range(space.file_offset, space.size.into())?;
    let mut out = Vec::new();
    for id in structures {
        let tag = map.tag(id).context("no structure")?;
        let (name, at) = (tag.name.clone().unwrap_or_default(), tag.location.context("nowhere")?.address);
        let bytes = read_bsp(&mut map, id)?;
        // A list a build put in the ordinary metadata is read from there.
        let list = |field: usize, stride: usize| -> Vec<Vec<u8>> {
            let word = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().expect("four bytes"));
            let root = TagView::new(&bytes, at).at(0, 0xa4).expect("a structure").to_vec();
            let (count, to) = (word(&root, field) as usize, word(&root, field + 4));
            let (from, own) = if to >= space.virtual_base && to < space.virtual_base + space.size { (&more, space.virtual_base) } else { (&bytes, at) };
            let start = to.wrapping_sub(own) as usize;
            if count == 0 { return Vec::new() }
            from[start..start + count * stride].chunks_exact(stride).map(<[u8]>::to_vec).collect()
        };
        let palette: Vec<String> = list(0x84, 0x88)
            .iter()
            .map(|e| map.tag(TagId(u32::from_le_bytes(e[0x24..0x28].try_into().expect("four")))).ok().and_then(|t| t.name.clone()).unwrap_or("none".into()))
            .collect();
        let clusters = list(0x9c, 0xb0);
        let wet = clusters.iter().filter(|c| i16::from_le_bytes([c[0x76], c[0x77]]) >= 0).count();
        let under_sky = clusters.iter().filter(|c| c[0x6c] as i8 >= 0).count();
        println!("{when}: {name}\n  weather {palette:?}\n  {wet} of {} clusters wet, {under_sky} with a sky, {} dry places", clusters.len(), list(0x8c, 0x18).len());
        for p in list(0x8c, 0x18) {
            let v: [f32; 4] = std::array::from_fn(|i| f32::from_le_bytes(p[4 * i..4 * i + 4].try_into().expect("four")));
            println!("    round {:7.1} {:7.1} {:7.1}, {:5.1} across, {} sides", v[0], v[1], v[2], 2.0 * v[3], u32::from_le_bytes(p[16..20].try_into().expect("four")));
        }
        out.push(Has { weather: palette, wet, clusters: clusters.len(), dry: list(0x8c, 0x18).len() });
    }
    Ok(out)
}
