//! Rain or snow laid in a level of the disc as a package's build lays it,
//! and what the built level then has. Writes no map.
//!
//! `weather_on_disc TAG-TREE MAP rain|snow AMOUNT`
use std::io::{Cursor, Read};
use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, bail};
use content::package::{Lock, Manifest, Package};
use content_hash::Sha256;
use map::{FourCC, Map, TagId};
use tags::decorators::read_bsp;
use tags::geometry::TagView;
use workspace::{Loaded, Target};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [tree, name, kind, amount] = &args[..] else { bail!("weather_on_disc TAG-TREE MAP rain|snow AMOUNT") };
    let tree = PathBuf::from(tree);
    let mut file = Vec::new();
    tags::repo::StoreFile::open(&tree, name)?.read_to_end(&mut file)?;
    let mut sky = sky_edit::Sky::default();
    let fall = if kind == "snow" { &mut sky.weather.snow } else { &mut sky.weather.rain };
    fall.amount = amount.parse::<f32>()?.into();
    let source = format!("{name}.weather.json");
    let text = serde_json::to_vec(&sky)?;
    let manifest = format!("[package]\nformat = 1\nid = \"rain\"\nname = \"Rain\"\n\n[[item]]\nkind = \"skybox\"\nsource = \"{source}\"\nmaps = [\"{name}\"]\n");
    let manifest = Manifest::from_toml(&manifest).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let lock = Lock::new([(source.clone(), Sha256::of(&text))].into());
    let package = Package::new(manifest, lock).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let loaded = Loaded { package, files: [(source, text)].into() };
    let target = Target { name, scope: workspace::scope_of_bytes(&file).context("no map")? };
    show("before", &file)?;
    let began = Instant::now();
    let built = workspace::build_map_settled(&file[..], &[loaded], &target, &["rain".to_owned()].into(), Some(&mut workspace::assets::Takes(tree)));
    let built = built.map_err(anyhow::Error::msg)?;
    println!("built in {:.1} s, {} bytes over {}", began.elapsed().as_secs_f32(), built.bytes.len(), file.len());
    for said in built.report.notes.iter().chain(&built.report.skipped) {
        println!("  {said}");
    }
    show("after", &built.bytes)
}

/// The weather of each of a map's structures.
fn show(when: &str, file: &[u8]) -> anyhow::Result<()> {
    let mut map = Map::from_reader(Cursor::new(file))?;
    let structures: Vec<TagId> = map.tags().iter().filter(|t| t.group == FourCC(*b"sbsp")).map(|t| t.id).collect();
    let space = map.metadata_space().context("no metadata")?;
    let more = map.read_file_range(space.file_offset, space.size.into())?;
    for id in structures {
        let tag = map.tag(id).context("no structure")?;
        let (name, at) = (tag.name.clone().unwrap_or_default(), tag.location.context("nowhere")?.address);
        let bytes = read_bsp(&mut map, id)?;
        // A list a build put in the ordinary metadata is read from there.
        let list = |field: usize, stride: usize| -> Vec<(Vec<u8>, bool)> {
            let word = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().expect("four bytes"));
            let root = TagView::new(&bytes, at).at(0, 0xa4).expect("a structure").to_vec();
            let (count, to) = (word(&root, field) as usize, word(&root, field + 4));
            let (from, own) = if to >= space.virtual_base && to < space.virtual_base + space.size { (&more, space.virtual_base) } else { (&bytes, at) };
            let from_own = own == at;
            let start = to.wrapping_sub(own) as usize;
            if count == 0 { return Vec::new() }
            from[start..start + count * stride].chunks_exact(stride).map(|c| (c.to_vec(), from_own)).collect()
        };
        let palette: Vec<String> = list(0x84, 0x88)
            .iter()
            .map(|(e, _)| map.tag(TagId(u32::from_le_bytes(e[0x24..0x28].try_into().expect("four")))).and_then(|t| t.name.clone()).unwrap_or("none".into()))
            .collect();
        let clusters = list(0x9c, 0xb0);
        let wet = clusters.iter().filter(|(c, _)| i16::from_le_bytes([c[0x76], c[0x77]]) >= 0).count();
        let under_sky = clusters.iter().filter(|(c, _)| c[0x6c] as i8 >= 0).count();
        println!("{when}: {name}\n  weather {palette:?}\n  {wet} of {} clusters wet, {under_sky} with a sky, {} dry places", clusters.len(), list(0x8c, 0x18).len());
        for (p, _) in list(0x8c, 0x18) {
            let v: [f32; 4] = std::array::from_fn(|i| f32::from_le_bytes(p[4 * i..4 * i + 4].try_into().expect("four")));
            println!("    round {:7.1} {:7.1} {:7.1}, {:5.1} across, {} sides", v[0], v[1], v[2], 2.0 * v[3], u32::from_le_bytes(p[16..20].try_into().expect("four")));
        }
    }
    Ok(())
}
