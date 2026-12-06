//! Retail data is opened only when explicitly requested; no game fixtures.
//!
//! A collision leaf's flags byte carries a first reference's bits 16 to 22
//! in its bits 1 to 7 (docs/formats/tags/collision.md, "BSP element"). That reads
//! a retail leaf as before only if every retail leaf leaves those bits
//! clear: then its first reference is its `u16` and its flags are bit 0.
use map::{FourCC, Map};
use std::fs::File;
use std::io::BufReader;
use tags::collision::{Bsp, COLL, Collision};
use tags::geometry::TagView;

fn check(bsp: &Bsp, what: &str) -> usize {
    for (i, l) in bsp.leaves.iter().enumerate() {
        assert!(
            l.flags <= 1 && l.first_ref <= 0xffff,
            "{what} leaf {i}: flags {:#x}, first reference {:#x}",
            l.flags,
            l.first_ref
        );
    }
    bsp.leaves.len()
}

#[test]
#[ignore = "requires retail ISO in H2_DISC"]
fn every_retail_leaf_leaves_flags_bits_1_to_7_clear() -> Result<(), Box<dyn std::error::Error>> {
    let disc = std::env::var_os("H2_DISC").ok_or("set H2_DISC to your retail ISO")?;
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&disc)?))?;
    let partition = iso.partition_offset();
    let (mut maps, mut leaves) = (0, 0);
    for entry in iso
        .entries()?
        .iter()
        .filter(|e| !e.is_dir && e.path.ends_with(".map"))
    {
        let base = partition + u64::from(entry.sector) * xiso::SECTOR;
        let mut map = Map::from_region(BufReader::new(File::open(&disc)?), base, entry.size.into())?;
        let tags: Vec<_> = map.tags().iter().map(|t| (t.id, t.group, t.location)).collect();
        for (id, group, location) in tags {
            if group == COLL {
                let c = Collision::read(&mut map, id)?;
                for b in c.bsps() {
                    leaves += check(b, &format!("{} coll {id:?}", entry.path));
                }
            } else if group == FourCC(*b"sbsp") {
                let Some(location) = location else { continue };
                let bytes = map.read_tag_bytes(id)?;
                let view = TagView::new(&bytes, location.address);
                let root = view.at(0, 0x200)?;
                for e in view.block(root, tags::pathfinding::SBSP_COLLISION_FIELD, Bsp::STRUCTURE_SIZE)? {
                    let at = e.as_ptr() as usize - bytes.as_ptr() as usize;
                    let b = Bsp::decode_structure(&bytes, location.address, at)?;
                    leaves += check(&b, &format!("{} sbsp {id:?}", entry.path));
                }
            }
        }
        maps += 1;
    }
    assert!(maps > 0, "disc contains no maps");
    println!("{maps} maps, {leaves} leaves: flags bits 1 to 7 clear on every one");
    Ok(())
}
