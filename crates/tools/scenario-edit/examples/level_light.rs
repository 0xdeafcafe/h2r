//! What a level's baked light takes in the browser's editor, and how far the
//! ground that two of its structures have is apart
//! (docs/apps/studio-web/viewport-desk.md, "The level's art"). It only reads.
//!
//! cargo run -p scenario-edit --example level_light -- DISC.iso [LEVEL ...]

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::path::Path;

use native_render::load;
use scenario_edit::native_view::sketch::{Shape, bytes_within, side_that_fits};
use scenario_edit::save::MapSource;
use scenario_edit::scene::resource_files;

/// The limits of `crates/apps/studio/src/app/browser/level_art.rs`.
const SHAPES: usize = 96 << 20;
const DRESSED_SHAPES: usize = 32 << 20;
const PAGES: usize = 48 << 20;
const PICTURES: usize = 64 << 20;
const SIDES: [u32; 4] = [1024, 512, 256, 128];

/// Two vertices nearer than this are the same place in two structures.
const SAME: f32 = 0.05;

const LEVELS: [&str; 3] = ["05a_deltaapproach", "03a_oldmombasa", "coagulation"];

fn mib(bytes: usize) -> String {
    format!("{:.1} MiB", bytes as f64 / f64::from(1 << 20))
}

fn cell(p: [f32; 3]) -> [i32; 3] {
    p.map(|v| (v / SAME).floor() as i32)
}

/// Every place a corner of `shape` is at, once.
fn corners(shape: &Shape) -> Vec<[f32; 3]> {
    let [all, _] = shape.surface(&|_| false);
    let places = all.iter().flat_map(|(_, tris)| tris).flat_map(|tri| tri.p);
    let bits: HashSet<[u32; 3]> = places.map(|p| p.map(f32::to_bits)).collect();
    bits.into_iter().map(|p| p.map(f32::from_bits)).collect()
}

/// How far each corner of `a` is from the nearest one of `b`, for those that
/// `b` has too, the least first.
fn apart(a: &[[f32; 3]], b: &[[f32; 3]]) -> Vec<f32> {
    let mut cells: HashMap<[i32; 3], Vec<[f32; 3]>> = HashMap::new();
    for &p in b {
        cells.entry(cell(p)).or_default().push(p);
    }
    let around = |at: [i32; 3]| (0..27).map(move |n| [at[0] + n % 3 - 1, at[1] + n / 3 % 3 - 1, at[2] + n / 9 - 1]);
    let nearest = |p: &[f32; 3]| {
        let there = around(cell(*p)).filter_map(|at| cells.get(&at)).flatten();
        let far = there.map(|q| p.iter().zip(q).map(|(a, b)| (a - b).powi(2)).sum::<f32>().sqrt());
        far.min_by(f32::total_cmp).filter(|far| *far < SAME)
    };
    let mut out: Vec<f32> = a.iter().filter_map(nearest).collect();
    out.sort_unstable_by(f32::total_cmp);
    out
}

fn level(name: &str, source: &MapSource) -> Result<(), Box<dyn Error>> {
    let (mut map, mut files) = (source.open()?, resource_files(source));
    let mut shapes = Vec::new();
    for index in 0..load::scenario_bsps(&mut map).map_err(|e| e.to_string())?.len() {
        shapes.push(Shape::plain(&mut map, &mut files, index)?);
    }
    println!("{name}: {} structures", shapes.len());

    let geometry: usize = shapes.iter().map(Shape::bytes).sum();
    let drawn = match geometry {
        n if n > SHAPES => "grey, past what the page holds",
        n if n > DRESSED_SHAPES => "a sketch, past what it holds with materials",
        _ => "by its materials, as far as their images fit",
    };
    println!("  vertices and indices  {}: {drawn}", mib(geometry));

    let pages: Vec<_> = shapes.iter().flat_map(Shape::page_images).map(|(_, image)| image).collect();
    let side = side_that_fits(pages.iter().copied(), &SIDES, PAGES);
    let at = |side: u32| pages.iter().map(|image| bytes_within(image, side)).sum::<usize>();
    // A page is on the disc once, however many palettes colour it.
    let stored: usize = shapes
        .iter()
        .map(|shape| {
            let each: HashMap<u16, usize> = shape
                .page_images()
                .into_iter()
                .map(|(key, image)| (key.page, image.lods.iter().flatten().map(|lod| lod.size as usize).sum()))
                .collect();
            each.values().sum::<usize>()
        })
        .sum();
    println!("  baked light           {} pages, {} on the disc, {} whole, {} ({} bytes) at {side} texels", pages.len(), mib(stored), mib(at(u32::MAX)), mib(at(side)), at(side));

    let bitmaps: HashSet<_> = shapes.iter().flat_map(Shape::base_bitmaps).collect();
    let heads: Vec<_> = bitmaps.into_iter().filter_map(|id| tags::Image::read(&mut map, id, 0).ok()).collect();
    let side = side_that_fits(heads.iter(), &SIDES, PICTURES);
    let bytes: usize = heads.iter().map(|image| bytes_within(image, side)).sum();
    println!("  base maps             {}, {} at {side} texels", heads.len(), mib(bytes));

    let places: Vec<_> = shapes.iter().map(corners).collect();
    for (i, a) in places.iter().enumerate() {
        for (j, b) in places.iter().enumerate().skip(i + 1) {
            let far = apart(a, b);
            let Some(most) = far.last() else { continue };
            let exact = far.iter().filter(|far| **far == 0.0).count();
            println!("  structures {i} and {j}    {} corners of both, {exact} in the very same place, half within {:.6}, the furthest {most:.6}", far.len(), far[far.len() / 2]);
        }
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let disc = args.next().ok_or("pass a disc image, and the levels to read")?;
    let named: Vec<String> = args.collect();
    let named = if named.is_empty() { LEVELS.map(str::to_owned).to_vec() } else { named };
    let maps = MapSource::disc_maps(Path::new(&disc))?;
    for name in named {
        let Some((_, source)) = maps.iter().find(|(map, _)| map.eq_ignore_ascii_case(&name)) else {
            return Err(format!("the disc has no level {name}").into());
        };
        level(&name, source)?;
    }
    Ok(())
}
