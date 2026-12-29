//! Lightmaps: every BSP's light as its bundle, and the pictures its
//! materials read as its texture pack.

use h3_convert::structure::bsp_names;
use h3_convert::{lighting, textures};
use h3_import::h3_store_losses::is_by_design;
use import_check::Faults;

use crate::disc::Source;

crate::every_map!("lightmaps", check);

fn check(source: &Source, stem: &str, f: &mut Faults) {
    let Some(mut set) = f.ok("opening the map", source.set(stem)) else { return };
    let Some(names) = f.ok("the structures' names", bsp_names(&mut set)) else { return };
    let mut lit = Vec::new();
    for n in 0..names.len() {
        let Some(l) = f.attempt(format!("BSP {n}: light"), || lighting::convert(&mut set, n, stem)) else { continue };
        if l.per_vertex.len() > l.bundle.streams.len() {
            f.add(format!("BSP {n}: {} instances lit by vertex and {} streams", l.per_vertex.len(), l.bundle.streams.len()));
        }
        lit.push((n, l.bundle.manifest.structure_checksum));
    }
    let (mut maps, mut left_out) = (0usize, 0usize);
    let mut packs = textures::BspPacks::new(&mut set);
    for (n, checksum) in lit {
        let packed = f.attempt(format!("BSP {n}: texture pack"), || {
            packs.build(n, checksum, &[]).map(|p| (p.maps.len(), p.losses.clone()))
        });
        let Some((count, losses)) = packed else { continue };
        maps += count;
        for why in losses {
            if is_by_design(&why) {
                left_out += 1;
            } else {
                f.add(format!("BSP {n}: texture pack: {why}"));
            }
        }
    }
    f.note(format!("{maps} picture(s) packed, {left_out} left out by design"));
}
