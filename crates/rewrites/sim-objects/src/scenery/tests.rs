use super::*;
use crate::lights::block_on;

/// A host that answers from fields and logs its callouts.
struct Fake {
    manager: i16,
    block: AnimationBlock,
    frames: i16,
    log: Vec<&'static str>,
}

impl Fake {
    fn new() -> Self {
        let mut block = AnimationBlock::default();
        block.set_tag(0x1234_0007);
        block.set_key_low(9);
        block.set_index(3);
        block.set_state(0);
        Fake { manager: 0x130, block, frames: 4, log: Vec::new() }
    }
}

impl SceneryHost for Fake {
    fn body(&self) -> u32 {
        0x7000_0000
    }
    fn manager(&self) -> i16 {
        self.manager
    }
    fn block(&self) -> AnimationBlock {
        self.block.clone()
    }
    fn definition(&self, tag: u32) -> u32 {
        tag ^ 0xd0
    }
    async fn advance(&mut self, _: u32) -> u32 {
        self.log.push("advance");
        0xaaaa_aa55
    }
    async fn lookup(&mut self, definition: u32, key: u32) -> Lookup {
        assert_eq!(definition, 0x1234_0007 ^ 0xd0);
        assert_eq!(key, 0x0003_0009);
        self.log.push("lookup");
        Lookup { eax: 0xbbbb_bb66, frames: self.frames }
    }
    async fn wake(&mut self, object: u32) -> u32 {
        assert_eq!(object, 0xe200_0001);
        self.log.push("wake");
        0xcccc_cc77
    }
}

const OBJECT: u32 = 0xe200_0001;

#[test]
fn no_block_returns_zero_over_the_body_address() {
    let mut h = Fake::new();
    h.manager = -1;
    let r = block_on(update(&mut h, OBJECT));
    assert_eq!(r.eax(), 0x7000_0000);
    assert!(h.log.is_empty());
}

#[test]
fn a_none_state_stops_after_the_advance() {
    let mut h = Fake::new();
    h.block.set_state(u32::MAX);
    let r = block_on(update(&mut h, OBJECT));
    assert_eq!((r.eax(), h.log.as_slice()), (0xaaaa_aa00, ["advance"].as_slice()));
}

#[test]
fn a_none_tag_or_index_does_not_look_up() {
    let mut h = Fake::new();
    h.block.set_tag(u32::MAX);
    assert_eq!(block_on(update(&mut h, OBJECT)).eax(), 0xffff_ff00);
    let mut h = Fake::new();
    h.block.set_index(0xffff);
    assert_eq!(block_on(update(&mut h, OBJECT)).eax(), 0x1234_0000);
    assert_eq!(h.log, ["advance"]);
}

#[test]
fn one_frame_looks_up_and_does_not_wake() {
    let mut h = Fake::new();
    h.frames = 1;
    let r = block_on(update(&mut h, OBJECT));
    assert_eq!((r.eax(), h.log.as_slice()), (0xbbbb_bb00, ["advance", "lookup"].as_slice()));
}

#[test]
fn many_frames_wake_the_scenery() {
    let mut h = Fake::new();
    let r = block_on(update(&mut h, OBJECT));
    assert_eq!((r.eax(), h.log.as_slice()), (0xcccc_cc01, ["advance", "lookup", "wake"].as_slice()));
    h.frames = -3;
    h.log.clear();
    assert_eq!(block_on(update(&mut h, OBJECT)).eax() & 0xff, 0, "a negative count is not above one");
}
