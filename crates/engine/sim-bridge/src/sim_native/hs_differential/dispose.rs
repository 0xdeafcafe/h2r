//! `engine::hs_runtime::dispose` against the lifted map disposal
//! `0x00209290`, on two copies of one guest that hold script globals past
//! the external prefix, a thread and scripts on. Every byte of the thread
//! and global pools, and the scripts-on byte, must match afterwards.
use super::*;
use guest_layout::datum::DatumArray;

/// The lifted disposal's entry.
const DISPOSE: u32 = 0x0020_9290;

fn populate(o: &mut Oracle) {
    let mut m = Shim::new(&mut o.ram);
    let cells = DatumArray::at(m.u32(hs_pool::GLOBALS).unwrap());
    for _ in 0..6 {
        cells.new_datum(&mut m).unwrap().expect("room for a global");
    }
    let threads = DatumArray::at(m.u32(hs_pool::THREADS).unwrap());
    threads.new_datum(&mut m).unwrap().expect("room for a thread");
    m.set_u8(threads.addr + 0x29, 1).unwrap();
    m.set_u8(engine::hs_update::ENABLED, 1).unwrap();
}

/// The two pools (threads from `THREADS`, cells to the syntax nodes) and
/// the scripts-on byte.
fn bytes(o: &mut Oracle) -> Vec<u8> {
    let m = Shim::new(&mut o.ram);
    let mut out = vec![0; (NODES - THREADS) as usize];
    m.read(THREADS, &mut out).unwrap();
    out.push(m.u8(engine::hs_update::ENABLED).unwrap());
    out
}

#[test]
fn the_rust_script_disposal_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let catalog = Catalog::from_xbe(image.xbe).unwrap();
    let scenario = tables(&catalog).scenario();
    let (mut lifted, mut rust) = (Oracle::new(image, &scenario), Oracle::new(image, &scenario));
    populate(&mut lifted);
    populate(&mut rust);
    assert_eq!(bytes(&mut lifted), bytes(&mut rust), "the same guest twice");
    lifted.call(DISPOSE);
    engine::hs_runtime::dispose(&mut Shim::new(&mut rust.ram)).unwrap();
    let (x, y) = (bytes(&mut lifted), bytes(&mut rust));
    if let Some(at) = x.iter().zip(&y).position(|(p, q)| p != q) {
        panic!("the pools differ at byte {at:#x} ({:#04x} lifted, {:#04x} Rust)", x[at], y[at]);
    }
    assert_eq!(*x.last().unwrap(), 0, "scripts are off");
}
