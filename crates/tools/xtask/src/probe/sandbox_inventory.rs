//! `cargo xtask probe h3-sandbox-inventory`: the Halo 3 multiplayer sandbox
//! inventory (docs/games/h3/sandbox-audit.md).

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use anyhow::{Context, Result};

use super::h3map::{H3Disc, be32, bei16};

const USAGE: &str = "\
cargo xtask probe h3-sandbox-inventory <halo3.iso> [groups] > inventory.tsv

For every map whose header says multiplayer (type 1), lists each weap, eqip,
vehi and bipd tag of the map's tag index (`groups`: a comma list, default
weap,eqip,vehi,bipd) with how many placements of the scenario's bipeds,
vehicles, equipment and weapons blocks name it (scnr +0xd4/+0xec/+0x104/+0x11c
through their palettes) and whether the map variant (Forge) palettes name it
(+0x1e8, +0x1f4, +0x200). Layouts: crates/games/h3-map (header.rs, map.rs,
defs/scnr.txt). Read only.

Columns: map, group, path, placed, forge, kind: a vehicle's filled type blocks
(vehi +0x310..+0x37c, defs/vehi.txt).
";

const VEHICLE_TYPES: [&str; 10] =
    ["human_tank", "human_jeep", "human_plane", "alien_scout", "alien_fighter", "turret", "mantis", "vtol", "chopper", "guardian"];

pub fn run(args: &[String]) -> Result<bool> {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{USAGE}");
        return Ok(true);
    }
    let Some(iso) = args.first() else {
        print!("{USAGE}");
        return Ok(false);
    };
    let groups: Vec<String> = match args.get(1) {
        Some(s) => s.split(',').map(str::to_string).collect(),
        None => ["weap", "eqip", "vehi", "bipd"].iter().map(|s| s.to_string()).collect(),
    };
    let disc = H3Disc::open(Path::new(iso))?;
    println!("map\tgroup\tpath\tplaced\tforge\tkind");
    for path in disc.map_paths() {
        let m = disc.open_map(&path)?;
        if m.map_type != 1 || m.tags.is_empty() {
            continue;
        }
        let stem = &path["maps/".len()..path.len() - ".map".len()];
        let scnr = (0..m.tags.len()).find(|&i| m.is(i, "scnr")).with_context(|| format!("{path} has no scnr tag"))?;
        let s = m.root(scnr, 0x7B8)?;
        let mut placed: HashMap<usize, u32> = HashMap::new();
        for (block, palette, size) in [(0xD4usize, 0xE0usize, 0x74usize), (0xEC, 0xF8, 0xA8), (0x104, 0x110, 0x8C), (0x11C, 0x128, 0xA8)] {
            let pal: Vec<u32> = m.block(&s, palette, 0x30)?.iter().map(|e| be32(e, 12)).collect();
            for e in m.block(&s, block, size)? {
                let p = bei16(&e, 0);
                if let Some(&d) = usize::try_from(p).ok().and_then(|x| pal.get(x)) {
                    if d != 0xFFFF_FFFF {
                        *placed.entry((d & 0xFFFF) as usize).or_insert(0) += 1;
                    }
                }
            }
        }
        let mut forge: BTreeSet<usize> = BTreeSet::new();
        for palette in [0x1E8usize, 0x1F4, 0x200] {
            for e in m.block(&s, palette, 0x30)? {
                let d = be32(&e, 12);
                if d != 0xFFFF_FFFF {
                    forge.insert((d & 0xFFFF) as usize);
                }
            }
        }
        for i in 0..m.tags.len() {
            let Some(g) = m.group(i) else { continue };
            if !groups.iter().any(|x| x == g) {
                continue;
            }
            let mut kind = String::new();
            if g == "vehi" {
                let root = m.root(i, 0x388)?;
                kind = VEHICLE_TYPES
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| be32(&root, 0x310 + 12 * k) != 0)
                    .map(|(_, t)| *t)
                    .collect::<Vec<_>>()
                    .join("+");
            }
            println!(
                "{}\t{}\t{}\t{}\t{}\t{}",
                stem,
                g,
                m.name(i),
                placed.get(&i).copied().unwrap_or(0),
                if forge.contains(&i) { "forge" } else { "" },
                kind
            );
        }
    }
    Ok(true)
}
