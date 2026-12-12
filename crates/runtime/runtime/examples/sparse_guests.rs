//! Measure sparse runtime fixture setup separately from compilation and test discovery.
//! Pass the number of simultaneous guests (a divisor of 128).
use runtime::{Dispatch, Guest, Runtime, guest::Permissions};

fn main() {
    let batch: usize = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "1".into())
        .parse()
        .unwrap();
    assert!(batch > 0 && 128 % batch == 0);
    for start in (0..128).step_by(batch) {
        let mut guests = Vec::with_capacity(batch);
        for i in start..start + batch {
            let mut guest = Guest::new();
            guest.map(0x10000, 8192, 0x4000, Permissions::RX).unwrap();
            guest.map(0x20000, 8192, 0x8000, Permissions::RW).unwrap();
            let rt = Runtime::new(guest, Dispatch::default());
            rt.memory().prepare_fast_pages();
            rt.memory().set_u32(0x20000, i as u32).unwrap();
            guests.push(rt);
        }
        for (i, rt) in guests.iter().enumerate() {
            assert_eq!(rt.memory().u32(0x20000).unwrap(), (start + i) as u32);
        }
    }
}
