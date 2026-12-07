//! Opt-in: the scripts of every retail map read the same from a memory
//! shaped like the loaded map (a table is found by its guest address) as
//! from the map file, and every node they reach reads. A node the graph
//! names beyond the table is an error, never a panic.
//!
//! ```sh
//! H2_DISC=disc/halo2.iso cargo test -p hs --release --test memory_disc -- --ignored --nocapture
//! ```
use std::{cell::RefCell, fs::File, io::BufReader};

#[test]
#[ignore = "needs H2_DISC pointing at your own disc image"]
fn scripts_read_from_memory_as_from_the_file() {
    let path = std::env::var_os("H2_DISC").expect("set H2_DISC to your disc image");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&path).unwrap())).unwrap();
    let mut oldmombasa = false;
    for e in iso
        .entries()
        .unwrap()
        .iter()
        .filter(|e| !e.is_dir && e.path.ends_with(".map"))
    {
        let base = iso.partition_offset() + u64::from(e.sector) * xiso::SECTOR;
        let mut map = map::Map::from_region(
            BufReader::new(File::open(&path).unwrap()),
            base,
            e.size.into(),
        )
        .unwrap();
        let Ok((scenario_base, _)) = hs::Scenario::read_header(&mut map) else { continue };
        let from_file = hs::Scenario::read(&mut map).unwrap();
        let map = RefCell::new(map);
        let read = |at: u32, len: usize| -> hs::Result<Vec<u8>> {
            let mut map = map.borrow_mut();
            let offset = map
                .file_offset(at, len as u32)
                .map_err(|er| hs::Error::Invalid(format!("unreadable at {at:#010x}: {er}")))?;
            Ok(map.read_file_range(offset, len as u64)?)
        };
        let from_memory = hs::Scenario::read_memory(scenario_base, &read)
            .unwrap_or_else(|er| panic!("{}: {er}", e.path));
        assert_eq!(from_file.table_bytes(), from_memory.table_bytes(), "{}", e.path);
        let reached = from_memory.reachable(from_memory.roots()).unwrap();
        for datum in &reached {
            from_memory.node(*datum).unwrap();
        }
        let past = hs::Datum(0xe3d0_0000 | from_memory.nodes().len() as u32);
        assert!(from_memory.node(past).is_err(), "{}", e.path);
        if e.path.contains("03a_oldmombasa") {
            oldmombasa = true;
            println!("03a_oldmombasa: {} nodes, {} reached", from_memory.nodes().len(), reached.len());
        }
    }
    assert!(oldmombasa, "03a_oldmombasa is on the disc");
}
